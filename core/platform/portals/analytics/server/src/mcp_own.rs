//! MCP tools of the use of DashApp itself, its replays, screen recordings of the organization's apps, and what is read
//! from providers through Integrations (Google Analytics, the app stores, SonarQube). For owners and admins, like the
//! pages; they run the same functions.

use crate::mcp::Span;
use crate::own_use::{self, OwnSettings};
use crate::recordings::{self, RecordingSettings};
use crate::{outside, replays};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct UseArgs {
    period: Span,
    /// For dashapp's platform team: every organization at once.
    all: bool,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct PageArgs {
    /// 1 and up; 50 to a page, newest first.
    page: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdArgs {
    /// The id as the list gives it.
    id: String,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct ReadArgs {
    period: Span,
    /// Read the provider again now instead of the answer of the last ten minutes.
    fresh: bool,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct FreshArgs {
    fresh: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

fn reason(call: &ToolCall) -> String {
    call.reason.clone().unwrap_or_default()
}

fn platform(call: &ToolCall, all: bool) -> ApiResult<()> {
    let team = call.person.as_ref().is_none_or(|p| p.user.admin);
    if all && !team {
        return Err(ApiError::forbidden(
            "Every organization at once is for dashapp's platform team.",
        ));
    }
    Ok(())
}

pub fn tools() -> Vec<McpTool> {
    let mut all = use_tools();
    all.extend(provider_tools());
    all
}

fn use_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_dashapp_use",
            "How the organization's people use DashApp's own portals in a period against the compared one: people, visits, pages opened and clicks, per day, per portal, the most opened pages and the most clicked elements. People are never named.",
            |call: ToolCall, a: UseArgs| async move {
                platform(&call, a.all)?;
                own_use::use_of(&call.state.records.db, &call.org, &a.period.query(), a.all).await
            },
        ),
        McpTool::read(
            "get_dashapp_use_settings",
            "Whether pages and clicks of DashApp itself are counted, whether whole visits are kept as replays, and for how many days.",
            |call: ToolCall, _: NoArgs| async move { own_use::settings(&call.state.records.db, &call.org).await },
        ),
        McpTool::write(
            "update_dashapp_use_settings",
            "Switches counting and replays of DashApp itself. Switching replays off deletes every kept replay.",
            |call: ToolCall, s: OwnSettings| async move {
                own_use::save_settings(&call.state.records, &call.org, &call.actor.email, s).await
            },
        )
        .confirmed(),
        McpTool::read(
            "list_replays",
            "Visits to DashApp's own pages kept as replays: portal, a short hash of the person, start, length, pages and clicks.",
            |call: ToolCall, a: PageArgs| async move { replays::list(&call.state.records.db, &call.org, a.page).await },
        ),
        McpTool::write(
            "watch_replay",
            "The steps of one replay in order (pages, clicks, scrolls, fields changed without what was typed, pictures of pages as boxes). The reason is written to the audit trail.",
            |call: ToolCall, a: IdArgs| async move {
                replays::watch(&call.state.records, &call.org, &call.actor.email, &a.id, &reason(&call)).await
            },
        ),
        McpTool::write(
            "delete_replay",
            "Deletes one replay for good.",
            |call: ToolCall, a: IdArgs| async move {
                replays::remove(&call.state.records, &call.org, &call.actor.email, &a.id).await
            },
        )
        .confirmed(),
        McpTool::read(
            "list_screen_recordings",
            "Screen recordings the organization's apps sent with the person's consent: app, platform, screens, frames, size, start and length, and whether recordings are on.",
            |call: ToolCall, a: PageArgs| async move { recordings::list(&call.state.records.db, &call.org, a.page).await },
        ),
        McpTool::write(
            "watch_screen_recording",
            "The frames of one screen recording in order, as file ids under recordings/frames. The reason is written to the audit trail.",
            |call: ToolCall, a: IdArgs| async move {
                recordings::watch(&call.state.records, &call.org, &call.actor.email, &a.id, &reason(&call)).await
            },
        ),
        McpTool::write(
            "delete_screen_recording",
            "Deletes one screen recording and its frames for good.",
            |call: ToolCall, a: IdArgs| async move {
                recordings::remove(&call.state.records, &call.org, &call.actor.email, &a.id).await
            },
        )
        .confirmed(),
        McpTool::write(
            "update_recording_settings",
            "Switches screen recordings of the organization's apps on or off, and the days a recording is kept (1 to 30).",
            |call: ToolCall, s: RecordingSettings| async move {
                recordings::save_settings(&call.state.records, &call.org, &call.actor.email, s).await
            },
        )
        .confirmed(),
    ]
}

fn provider_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_provider_settings",
            "Which Google Analytics property, App Store app, Google Play package and SonarQube project Analytics reads, and through which connection of Integrations.",
            |call: ToolCall, _: NoArgs| async move {
                outside::load(&call.state.records.db, &call.org).await
            },
        ),
        McpTool::write(
            "update_provider_settings",
            "Sets what Analytics reads from providers. Every field is replaced; an empty connection uses the default one in Integrations.",
            |call: ToolCall, s: outside::Outside| async move {
                outside::save(&call.state.records, &call.org, &call.actor.email, s).await
            },
        ),
        McpTool::read(
            "get_google_analytics_report",
            "The Google Analytics 4 property's figures in a period against the compared one: active and new users, sessions, views, engagement, session length, per day, by source, country and device, and the most read pages. Read through Integrations.",
            |call: ToolCall, a: ReadArgs| async move {
                outside::google_of(
                    &call.state.records,
                    &call.org,
                    &call.actor.email,
                    &a.period.query(),
                    a.fresh,
                )
                .await
            },
        ),
        McpTool::read(
            "get_app_store_reviews",
            "Ratings and reviews of the apps in the App Store and Google Play in a period against the compared one, and the newest reviews. Read through Integrations.",
            |call: ToolCall, a: ReadArgs| async move {
                outside::stores_of(
                    &call.state.records,
                    &call.org,
                    &call.actor.email,
                    &a.period.query(),
                    a.fresh,
                )
                .await
            },
        ),
        McpTool::read(
            "list_app_store_readings",
            "The daily readings of the App Store and Google Play, the newest first: how many reviews were read, how many were new, and why one failed.",
            |call: ToolCall, _: NoArgs| async move {
                crate::store_days::log_of(&call.state.records.db, &call.org).await
            },
        ),
        McpTool::read(
            "get_code_quality",
            "What SonarQube measured of the project now: the quality gate and its conditions, bugs, vulnerabilities, hotspots, code smells, coverage, duplication, debt and the worst open issues. Read through Integrations.",
            |call: ToolCall, a: FreshArgs| async move {
                outside::code_of(&call.state.records, &call.org, &call.actor.email, a.fresh).await
            },
        ),
    ]
}
