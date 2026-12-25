//! MCP tools of Logs: what its pages do, for a person's AI app. Reading is for every member of the portal; deleting,
//! settings and keys are for owners and admins, with a reason, and with `confirm: true` where nothing brings it back.

use crate::figures::{self, Period};
use crate::find::{self, Cond, Search, Wipe};
use crate::groups::{self, BugAsk, Decision, Wanted};
use crate::intake::{self, NewKey};
use crate::settings::{self, Settings};
use crate::{alerts, blocked};
use portal_engine::error::ApiError;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct FindLogs {
    /// telemetry (what apps logged), message-logs, payment-logs, campaign-logs (a campaign each) or campaign-recipient-logs
    /// (a person of a campaign each; filter by the campaign key of a campaign log).
    kind: String,
    /// Words to look for anywhere in a log.
    #[serde(default)]
    q: String,
    /// Filters that all have to fit, such as level eq error, or occurredAt gte 2026-12-01.
    #[serde(default)]
    filters: Vec<Cond>,
    /// Starts at 1.
    #[serde(default)]
    page: u64,
    /// 1 to 100 rows; 25 when left out.
    #[serde(default)]
    page_size: i64,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct DeleteLogs {
    /// telemetry or message-logs; payments and campaigns cannot be deleted.
    kind: String,
    /// The same words as in search_logs.
    #[serde(default)]
    q: String,
    /// The same filters as in search_logs.
    #[serde(default)]
    filters: Vec<Cond>,
    /// The `at` of that search: logs that came later stay.
    before: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Days {
    /// The last so many days, 1 to 366; 7 when left out.
    #[serde(default)]
    days: Option<i64>,
    /// Or a first day, such as 2026-12-01, with `to`.
    #[serde(default)]
    from: Option<String>,
    /// The last day.
    #[serde(default)]
    to: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct OneId {
    /// Its id, from the list.
    id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct DecideError {
    /// The error's id, from error_groups.
    id: String,
    /// open, resolved (opens again by itself when it happens again) or ignored (stays quiet, keeps counting).
    status: String,
    /// Why, or what fixed it.
    #[serde(default)]
    note: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ErrorBug {
    /// The error's id, from error_groups.
    id: String,
    /// What the bug is called; the error's own line when left out.
    #[serde(default)]
    title: String,
    /// low, medium (when left out), high or critical.
    #[serde(default)]
    severity: String,
    /// What somebody should know.
    #[serde(default)]
    description: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ImportFile {
    /// The file's content as JSON.
    file: serde_json::Value,
}

fn error_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "error_groups",
            "The errors the apps reported, the same ones together: how often, first and last, how many people, in which releases, and whether each is open, resolved or ignored",
            |c: ToolCall, w: Wanted| async move { groups::list(&c.state.records, &c.org, &w).await },
        )
        .for_members(),
        McpTool::read(
            "error_group",
            "One error with its stack trace, how often it happened on each of the last 30 days and its newest logs",
            |c: ToolCall, a: OneId| async move {
                groups::detail(&c.state.records, &c.org, &a.id).await
            },
        )
        .for_members(),
        McpTool::write(
            "decide_error_group",
            "Mark an error as resolved, ignored or open again",
            |c: ToolCall, a: DecideError| async move {
                let d = Decision { status: a.status, note: a.note };
                groups::decide(&c.state.records, &c.org, &a.id, &d, &c.actor.email).await
            },
        )
        .for_members(),
        McpTool::write(
            "open_error_bug",
            "Open a bug in the Tests portal for an error, once until it is resolved and happens again",
            |c: ToolCall, a: ErrorBug| async move {
                let ask = BugAsk { title: a.title, severity: a.severity, description: a.description };
                groups::ask_for_bug(&c.state.records, (&c.org, &c.org), &a.id, &ask, &c.actor.email).await
            },
        )
        .for_members(),
    ]
}

pub fn tools() -> Vec<McpTool> {
    let mut all = error_tools();
    all.extend(log_tools());
    all
}

fn log_tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "import_logs",
            "Add the logs of an exported JSON file (the object or list in `file`); logs that are here already are skipped.",
            |c: ToolCall, a: ImportFile| async move {
                crate::routes::take_in(&c.state.records, &c.org, &c.actor.email, &a.file).await
            },
        ),
        McpTool::read(
            "search_logs",
            "Logs of the apps, messages or payments by words and filters, newest first, with how many there are and, for payments, what they add up to",
            |c: ToolCall, a: FindLogs| async move {
                let s = Search { q: a.q, filters: a.filters, page: a.page, page_size: a.page_size, sort: None };
                find::search(&c.state.records, &c.org, &a.kind, &s).await
            },
        )
        .for_members(),
        McpTool::read(
            "log_figures",
            "The Monitoring page: logs per level and day, the errors seen most, messages delivered, payments, blocked requests, events per portal and alert rules, with the period before to compare",
            |c: ToolCall, a: Days| async move {
                let period = Period { days: a.days, from: a.from, to: a.to, today: None };
                figures::read(&c.state.records, &c.org, &period).await
            },
        )
        .for_members(),
        McpTool::read(
            "blocked_traffic",
            "What the rate limits refused in the last 24 hours, and what watching rules would have refused: per hour, by rule, by caller and by portal",
            |c: ToolCall, _: NoArgs| async move { blocked::stats(&c.state.records, &c.org).await },
        )
        .for_members(),
        McpTool::read(
            "alerts_now",
            "Every alert rule with what it counts right now, what is usual, and when it last told somebody",
            |c: ToolCall, _: NoArgs| async move {
                Ok(json!({ "items": alerts::now(&c.state.records, &c.org).await? }))
            },
        )
        .for_members(),
        McpTool::write(
            "send_test_alert",
            "Send one alert rule's message now, marked as a test, to whoever the rule tells",
            |c: ToolCall, a: OneId| async move { alerts::test(&c.state.records, &c.org, &a.id).await },
        ),
        McpTool::write(
            "delete_logs",
            "Delete every log a search found, for good. Search first with the same words and filters, tell the person how many there are, and pass that answer's `at` as `before`",
            |c: ToolCall, a: DeleteLogs| async move {
                if a.q.trim().is_empty() && a.filters.is_empty() {
                    return Err(ApiError::bad_request("Say which logs: words or at least one filter."));
                }
                let w = Wipe { ids: Vec::new(), q: a.q, filters: a.filters, before: Some(a.before) };
                let why = c.reason.clone().unwrap_or_default();
                let n = find::wipe(&c.state.records, &c.org, &a.kind, &w, &c.actor.email, &why).await?;
                Ok(json!({ "deleted": n }))
            },
        )
        .confirmed(),
        McpTool::read(
            "log_settings",
            "Which levels are kept and for how many days, how long message logs stay, and the targets of the Monitoring page",
            |c: ToolCall, _: NoArgs| async move { settings::read(&c.state.records, &c.org).await },
        )
        .for_members(),
        McpTool::write(
            "save_log_settings",
            "Change what is kept. Send all of it, starting from log_settings. Fewer days delete the older logs at the next daily clean-up, for good",
            |c: ToolCall, s: Settings| async move {
                settings::save(&c.state.records, &c.org, &s, &c.actor.email).await?;
                Ok(s)
            },
        )
        .confirmed(),
        McpTool::read(
            "log_keys",
            "The keys apps send logs with and tools read them with; never the keys themselves",
            |c: ToolCall, _: NoArgs| async move {
                Ok(json!({ "items": intake::list_keys(&c.state.records, &c.org).await? }))
            },
        ),
        McpTool::write(
            "make_log_key",
            "Make a key to send logs (write) or to read them (read). The answer shows it once: give it to the person and keep it nowhere else",
            |c: ToolCall, new: NewKey| async move {
                intake::make_key(&c.state.records, &c.org, &new, &c.actor.email).await
            },
        ),
        McpTool::write(
            "revoke_log_key",
            "Stop a key at once and for good; whatever uses it can no longer send or read logs",
            |c: ToolCall, a: OneId| async move {
                intake::revoke_key(&c.state.records, &c.org, &a.id, &c.actor.email).await
            },
        )
        .confirmed(),
    ]
}
