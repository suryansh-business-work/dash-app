//! MCP tools for the platform team's end to end and stress tests. They call the same functions as the routes, so each
//! one refuses a signed-in person who is not of the platform team; the operator's own client is.

use crate::e2e::{self, E2eSettings};
use crate::safety;
use crate::stress::{self, StressSettings};
use crate::util::Who;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;
use serde_json::{Value, json};

macro_rules! args {
    ($(#[$doc:meta])* $name:ident { $($(#[$field_doc:meta])* $field:ident: $kind:ty,)* }) => {
        $(#[$doc])*
        #[derive(Deserialize, schemars::JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct $name { $($(#[$field_doc])* $field: $kind,)* }
    };
}

args!(NoArgs {});
args!(E2eStartArgs {
    /// The project's id; leave out for the one in the settings.
    #[serde(default)]
    project: String,
    /// The suites to run; leave out for the ones in the settings.
    #[serde(default)]
    suites: Option<Vec<String>>,
    /// The branch or tag; leave out for the one in the settings.
    #[serde(default, rename = "ref")]
    git_ref: String,
});
args!(E2eSettingsArgs {
    /// Every setting, as tests_e2e_get_settings answers them.
    settings: E2eSettings,
    /// The `version` you read.
    expected_version: i64,
});
args!(StressSettingsArgs {
    /// Every setting, as tests_stress_get_settings answers them.
    settings: StressSettings,
    /// The `version` you read.
    expected_version: i64,
});
args!(RunArgs {
    /// The stress run's id.
    run: String,
});

/// The platform team: the operator's client, or a signed-in person who is of it.
fn who(call: &ToolCall) -> Who {
    let mut who = Who::operator(&call.actor.email);
    who.platform = call.person.as_ref().is_none_or(|p| p.user.admin);
    who
}

pub fn tools() -> Vec<McpTool> {
    let mut all = e2e_tools();
    all.extend(stress_tools());
    all
}

fn e2e_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "tests_e2e_runs",
            "The newest end to end runs started from the portal (who, when, suites, status), whether a run can be started, and the safety mode. Platform team only.",
            |call: ToolCall, _: NoArgs| async move {
                e2e::list(&call.state.records, &call.org, &who(&call)).await
            },
        ),
        McpTool::write(
            "tests_e2e_start",
            "Start an end to end run: Integrations starts the organization's GitHub workflow, and the run stays \"started\" until the CI sends its results. Platform team only.",
            |call: ToolCall, a: E2eStartArgs| async move {
                let input = e2e::Start { project: a.project, suites: a.suites, git_ref: a.git_ref };
                Ok(e2e::start(&call.state.records, &call.org, &who(&call), &input).await?.json())
            },
        )
        .confirmed(),
        McpTool::read(
            "tests_e2e_get_settings",
            "The end to end settings: repository and workflow, schedule, safety mode and the Slack channel that hears of a failed run. Platform team only.",
            |call: ToolCall, _: NoArgs| async move {
                Ok(json!(e2e::settings(&call.state.records, &call.org, &who(&call)).await?))
            },
        ),
        McpTool::write(
            "tests_e2e_save_settings",
            "Change the end to end settings. Send every setting. Platform team only.",
            |call: ToolCall, a: E2eSettingsArgs| async move {
                let input = e2e::Save { settings: a.settings, version: a.expected_version };
                Ok(json!(e2e::save(&call.state.records, &call.org, &who(&call), &input).await?))
            },
        ),
        McpTool::read(
            "tests_safety_mode",
            "Whether the safety mode is on (outgoing messages held for an end to end run), since when, until when and for which run.",
            |call: ToolCall, _: NoArgs| async move {
                who(&call).must_be_platform("see the safety mode")?;
                let now = safety::current(&call.state.records, &call.org).await?;
                Ok(json!({ "safety": now.map(|r| r.json()) }))
            },
        ),
        McpTool::write(
            "tests_safety_mode_end",
            "End the safety mode now, so held messages are released (or cleared for the test accounts, if the settings say so). Platform team only.",
            |call: ToolCall, _: NoArgs| async move {
                e2e::end_safety(&call.state.records, &call.org, &who(&call)).await
            },
        ),
        McpTool::read(
            "tests_slack_channels",
            "The channels of the organization's Slack workspace, to choose where a failed run is told. Platform team only.",
            |call: ToolCall, _: NoArgs| async move {
                e2e::channels(&call.state.records, &call.org, &who(&call)).await
            },
        ),
    ]
}

fn stress_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "tests_stress_runs",
            "The newest stress tests and the limits they are held to (allowed staging host, most users, longest run). Platform team only.",
            |call: ToolCall, _: NoArgs| async move {
                stress::list(&call.state.records, &call.org, &who(&call)).await
            },
        ),
        McpTool::write(
            "tests_stress_start",
            "Start a stress test against the allowed staging host: scenario, users, duration, ramp and target. The limits are checked on the server. Platform team only.",
            |call: ToolCall, a: stress::Start| async move {
                Ok(stress::start(&call.state.records, &call.org, &who(&call), &a).await?.json())
            },
        )
        .confirmed(),
        McpTool::read(
            "tests_stress_live",
            "One stress test with what it measured so far: users, requests per second, errors and times, report by report. Platform team only.",
            |call: ToolCall, a: RunArgs| async move {
                stress::live_view(&call.state.records, &call.org, &who(&call), &a.run).await
            },
        ),
        McpTool::write(
            "tests_stress_stop",
            "Stop a stress test: its runner stops at its next report. Platform team only.",
            |call: ToolCall, a: RunArgs| async move {
                Ok::<Value, _>(stress::stop(&call.state.records, &call.org, &who(&call), &a.run).await?.json())
            },
        ),
        McpTool::read(
            "tests_stress_get_settings",
            "The stress test settings: switched on or off, the workflow, the allowed staging host and the limits. Platform team only.",
            |call: ToolCall, _: NoArgs| async move {
                Ok(json!(stress::settings(&call.state.records, &call.org, &who(&call)).await?))
            },
        ),
        McpTool::write(
            "tests_stress_save_settings",
            "Change the stress test settings. Send every setting. The allowed host must be a staging host. Platform team only.",
            |call: ToolCall, a: StressSettingsArgs| async move {
                let input = stress::Save { settings: a.settings, version: a.expected_version };
                Ok(json!(stress::save(&call.state.records, &call.org, &who(&call), &input).await?))
            },
        ),
    ]
}
