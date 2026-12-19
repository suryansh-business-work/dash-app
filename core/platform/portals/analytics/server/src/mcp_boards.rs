//! MCP tools of dashboards people build, insights and explanations. They run the same functions as the pages. A plain
//! member may call them: what each answers is what that person sees in the portal.

use crate::dashboards::{self, Draft};
use crate::explain;
use crate::insights;
use crate::mcp::Span;
use crate::metrics::{self, Metric, Viewer};
use crate::notes;
use crate::readers;
use crate::routes;
use crate::store;
use crate::templates;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct PeriodArgs {
    period: Span,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MetricArgs {
    metric: Metric,
    #[serde(default)]
    period: Span,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OpenArgs {
    dashboard_id: String,
    /// The dashboard's own period when left out.
    #[serde(default)]
    period: Span,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdArgs {
    dashboard_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewArgs {
    dashboard: Draft,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChangeArgs {
    dashboard_id: String,
    /// The version that was read; refused when somebody changed it since.
    version: i64,
    /// The whole dashboard as it should be, with the ids of the figures that stay.
    dashboard: Draft,
}

async fn send(call: &ToolCall, id: &str) -> ApiResult<Value> {
    let r = &call.state.records;
    let v = Viewer::of_call(call);
    let saved = dashboards::find(r, &call.org, &v, id).await?;
    let link = routes::portal_link(&call.state, &call.org);
    let sent = dashboards::deliver(r, &call.org, &saved, store::now(), &link).await?;
    Ok(json!({ "sent": sent }))
}

pub fn tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_figures_to_chart",
            "What a dashboard can show: per portal what is counted there and by which fields, the numbers that can be added up, the ready figures and how events of the own apps are split. Read it before making a dashboard.",
            |call: ToolCall, _: NoArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                let rules = readers::rules_of(&r.db, &call.org).await?;
                Ok(metrics::catalog(r, &v, &rules))
            },
        )
        .for_members(),
        McpTool::read(
            "read_figure",
            "One figure of any portal, of the own apps' events or of the ready dashboards, in a period against the compared one, with its course and its split.",
            |call: ToolCall, a: MetricArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                dashboards::read_of(r, &call.org, &v, &a.period.query(), &a.metric).await
            },
        )
        .for_members(),
        McpTool::read(
            "find_what_moved_a_figure",
            "Takes a figure apart by everything known about it (status, category, owner, platform, screen, version…) and lists the parts that moved the most against the compared period first. It shows where a change is, not why.",
            |call: ToolCall, a: MetricArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                dashboards::behind_of(r, &call.org, &v, &a.period.query(), &a.metric).await
            },
        )
        .for_members(),
        McpTool::read(
            "get_insights",
            "What deserves a look in a period: missed targets and the largest changes over every dashboard and portal, each with the metric to look into.",
            |call: ToolCall, a: PeriodArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                insights::list_of(r, &call.org, &v, &a.period.query()).await
            },
        )
        .for_members(),
        McpTool::read(
            "explain_figure",
            "A few sentences by the organization's own AI on what changed in a figure, from that figure's numbers only. `unsupported` lists numbers in the text that are not among them.",
            |call: ToolCall, a: MetricArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                explain::metric_of(r, &call.org, &v, &a.period.query(), &a.metric).await
            },
        )
        .for_members(),
        McpTool::read(
            "list_chart_notes",
            "What happened on the days of a period, as people noted it under the charts. Add one with create_record in the module chart-notes.",
            |call: ToolCall, a: PeriodArgs| async move {
                notes::list_of(&call.state.records, &call.org, &a.period.query()).await
            },
        )
        .for_members(),
        McpTool::read(
            "list_dashboards",
            "The dashboards people built that the caller may open, and ready-made ones to start from.",
            |call: ToolCall, _: NoArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                let all = dashboards::list_of(r, &call.org, &v).await?;
                Ok(json!({
                    "dashboards": all.iter().map(|s| s.json(&v)).collect::<Vec<_>>(),
                    "templates": templates::for_viewer(r, &v),
                }))
            },
        )
        .for_members(),
        McpTool::read(
            "read_dashboard",
            "One dashboard with all its figures for its own or another period.",
            |call: ToolCall, a: OpenArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                dashboards::data_of(r, &call.org, &v, &a.dashboard_id, a.period.query()).await
            },
        )
        .for_members(),
        McpTool::write(
            "create_dashboard",
            "Makes a dashboard. It is private to the caller unless sharing says people or team.",
            |call: ToolCall, a: NewArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                let saved = dashboards::create_of(r, &call.org, &v, a.dashboard).await?;
                Ok(saved.json(&v))
            },
        )
        .for_members(),
        McpTool::write(
            "update_dashboard",
            "Replaces a dashboard by the one given: read it first and send all of it.",
            |call: ToolCall, a: ChangeArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                let key = (a.dashboard_id.as_str(), a.version);
                let saved = dashboards::update_of(r, &call.org, &v, key, a.dashboard).await?;
                Ok(saved.json(&v))
            },
        )
        .for_members(),
        McpTool::write(
            "delete_dashboard",
            "Deletes a dashboard for everybody it is shared with. It cannot be taken back, and alerts on its figures stop working.",
            |call: ToolCall, a: IdArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                dashboards::delete_of(r, &call.org, &v, &a.dashboard_id).await
            },
        )
        .for_members()
        .confirmed(),
        McpTool::write(
            "send_dashboard_mail",
            "Mails a dashboard now to the people on its list.",
            |call: ToolCall, a: IdArgs| async move {
                if a.dashboard_id.trim().is_empty() {
                    return Err(ApiError::bad_request("Say which dashboard."));
                }
                send(&call, &a.dashboard_id).await
            },
        )
        .confirmed(),
    ]
}
