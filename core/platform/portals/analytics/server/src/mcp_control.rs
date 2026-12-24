//! MCP tools of data control: the portal's jobs, what is stored and its limit, deleting a part of it, app downloads, and
//! who opens the ready dashboards.

use crate::bulk::{self, Counted, Part};
use crate::installs::{self, Sent};
use crate::mcp::Span;
use crate::readers::{self, Rule};
use crate::storage::{self, Limit};
use crate::{jobs, routes, store, technical};
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct JobArgs {
    /// The job's key, like analytics.sweep.
    job: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RunsArgs {
    /// The job's key, like analytics.sweep.
    job: String,
    #[serde(default)]
    page: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DeleteArgs {
    /// The part, exactly as it was counted.
    part: Part,
    /// What count_tracking_data answered: the delete is refused when that is no longer true.
    counted: Counted,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LimitArgs {
    /// The organization's slug.
    organization: String,
    /// In megabytes; left out, the limit is taken away.
    #[serde(default)]
    megabytes: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LogArgs {
    /// The page of the log, the newest lines first (50 to a page). Default 1.
    page: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct InstallArgs {
    /// The id of the source (an app) the numbers are of.
    source: String,
    /// Up to 1000 days. A day sent again replaces its number.
    days: Vec<Sent>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReaderArgs {
    /// The dashboard, as list_dashboard_readers names it.
    dashboard: String,
    rule: Rule,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TechnicalArgs {
    /// server, database, answers, background or keys.
    dashboard: String,
    #[serde(default)]
    period: Span,
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_analytics_jobs",
            "The portal's own repeating work (alerts and mails, deleting old data, counting storage): how often each runs, when next, and how it last ended. For the platform team.",
            |call: ToolCall, _: NoArgs| async move {
                jobs::for_team(&call)?;
                jobs::list_of(&call.state.records.db).await
            },
        ),
        McpTool::read(
            "list_analytics_job_runs",
            "The runs of one job of the last 30 days, newest first, with how long each took and what it did. For the platform team.",
            |call: ToolCall, a: RunsArgs| async move {
                jobs::for_team(&call)?;
                jobs::runs_of(&call.state.records.db, &a.job, a.page).await
            },
        ),
        McpTool::write(
            "run_analytics_job",
            "Runs one job now instead of at its next time. For the platform team.",
            |call: ToolCall, a: JobArgs| async move {
                jobs::for_team(&call)?;
                jobs::run_now(&call.state.records, &call.actor.email, &a.job).await
            },
        )
        .confirmed(),
        McpTool::read(
            "get_platform_dashboard",
            "A technical dashboard of the platform itself against the compared period: server (processor, memory, disk, load, restarts), database (size, growth, answer time), answers (how long portals and their tools take, with p95, and errors), background (failed background jobs per portal) keys (configuration keys that are missing, never a value) or stress (stress tests by scenario). `since` is when readings began. For the platform team.",
            |call: ToolCall, a: TechnicalArgs| async move {
                jobs::team_call(&call, technical::REFUSAL)?;
                let db = &call.state.records.db;
                technical::board_of(db, &call.org, &a.dashboard, &a.period.query()).await
            },
        ),
        McpTool::read(
            "get_stored_data",
            "What the organization stores in Analytics: rows and bytes per kind, how fast it grows, its limit and when that is reached.",
            |call: ToolCall, _: NoArgs| async move {
                storage::storage_of(&call.state.records.db, &call.org).await
            },
        ),
        McpTool::write(
            "count_stored_data",
            "Counts what the organization stores again now, instead of once a day.",
            |call: ToolCall, _: NoArgs| async move {
                let r = &call.state.records;
                let link = routes::portal_link(&call.state, &call.org);
                storage::measure(r, &call.org, &link).await?;
                storage::storage_of(&r.db, &call.org).await
            },
        ),
        McpTool::read(
            "list_storage_by_organization",
            "What every organization stores in Analytics and its limit, the largest first. For the platform team.",
            |call: ToolCall, _: NoArgs| async move {
                storage::for_team(&call)?;
                storage::all_of(&call.state.records.db).await
            },
        ),
        McpTool::write(
            "set_storage_limit",
            "Gives an organization a limit on what it stores in Analytics, or takes it away. Its owners and admins are mailed at 80 and 100 percent; nothing is deleted or refused. For the platform team.",
            |call: ToolCall, a: LimitArgs| async move {
                storage::for_team(&call)?;
                let limit = Limit {
                    org: a.organization,
                    megabytes: a.megabytes,
                    reason: call.reason.clone().unwrap_or_default(),
                };
                storage::save_limit(&call.state.records, &call.actor.email, limit).await
            },
        )
        .confirmed(),
        McpTool::read(
            "count_tracking_data",
            "Counts the events and visits of a range of days, of one source or both. Nothing is deleted: do this first, then show the person the numbers.",
            |call: ToolCall, a: Part| async move {
                bulk::count_of(&call.state.records.db, &call.org, &a).await
            },
        ),
        McpTool::write(
            "delete_tracking_data",
            "Deletes the events and visits that count_tracking_data counted, for good. Reports of those days change. Ask the user first.",
            |call: ToolCall, a: DeleteArgs| async move {
                let r = &call.state.records;
                let by = &call.actor.email;
                let why = call.reason.clone().unwrap_or_default();
                bulk::delete_of(r, &call.org, by, &a.part, &a.counted, &why).await
            },
        )
        .confirmed(),
        McpTool::write(
            "record_app_downloads",
            "Keeps how often an app was downloaded per day, platform and country, as the app stores counted it. A day sent again replaces its number. get_business_dashboard installs shows them.",
            |call: ToolCall, a: InstallArgs| async move {
                let r = &call.state.records;
                installs::record_of(r, &call.org, &call.actor.email, &a.source, a.days).await
            },
        ),
        McpTool::read(
            "list_days_without_app_downloads",
            "Which of the last 31 days have no number of the app stores yet, the newest first: send them with record_app_downloads.",
            |call: ToolCall, _: NoArgs| async move {
                let db = &call.state.records.db;
                installs::missing_of(db, &call.org, store::now()).await
            },
        ),
        McpTool::read(
            "list_app_download_syncs",
            "How numbers of the app stores came in, the newest first: when, from which source, by a key of the organization's own job, a file or an assistant, how many days and downloads, or why they were refused.",
            |call: ToolCall, a: LogArgs| async move {
                installs::log_of(&call.state.records, &call.org, a.page.unwrap_or(1)).await
            },
        ),
        McpTool::read(
            "list_dashboard_readers",
            "Who may open each ready dashboard, and the members there are to choose from.",
            |call: ToolCall, _: NoArgs| async move {
                readers::list_of(&call.state.records, &call.org).await
            },
        ),
        McpTool::write(
            "set_dashboard_readers",
            "Says who opens a ready dashboard: usual, managers (owners and admins), people (those named, with owners and admins) or team (everybody in Analytics). It also decides exports, saved reports, insights and figures on own dashboards. Ask the user first.",
            |call: ToolCall, a: ReaderArgs| async move {
                let r = &call.state.records;
                readers::save(r, &call.org, &call.actor.email, &a.dashboard, a.rule).await
            },
        )
        .confirmed(),
    ]
}
