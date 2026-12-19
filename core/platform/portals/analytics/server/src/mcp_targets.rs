//! MCP tools of people's monthly targets and of the growth planner. They run the same functions as the pages. A plain
//! member may call the ones for members: they read and report on their own targets, and keep plans.

use crate::metrics::Viewer;
use crate::planner::{self, ModelIn, PlanIn, Sum};
use crate::target_reminders::{self, Reminders};
use crate::team_targets::{self as targets, Again, Change, NewTarget, ReportIn, ReviewIn, Wanted};
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdArgs {
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChangeArgs {
    target_id: String,
    change: Change,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReportArgs {
    target_id: String,
    report: ReportIn,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewArgs {
    target_id: String,
    review: ReviewIn,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AgainArgs {
    target_id: String,
    /// The version that was read.
    version: i64,
    /// Why it is opened again: its history keeps it, and the person reads it.
    why: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlanArgs {
    /// The plan to change; left out for a new one.
    #[serde(default)]
    plan_id: Option<String>,
    plan: PlanIn,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ModelArgs {
    /// The model to change; left out for a new one.
    #[serde(default)]
    model_id: Option<String>,
    body: ModelIn,
}

fn people() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_team_targets",
            "People's monthly targets with their goals, report and review. Owners and admins see everybody's, anybody else their own.",
            |call: ToolCall, w: Wanted| async move {
                let v = Viewer::of_call(&call);
                targets::list_of(&call.state.records, &call.org, &v, w).await
            },
        )
        .for_members(),
        McpTool::read(
            "get_team_target",
            "One monthly target with its history and what the caller may do with it.",
            |call: ToolCall, a: IdArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                let t = targets::find(r, &call.org, &v, &a.id).await?;
                targets::shown(r, &call.org, &v, &t).await
            },
        )
        .for_members(),
        McpTool::read(
            "get_team_target_summary",
            "Where this month's targets stand: how many, who reported, the average completion, what waits for a review, and which of the caller's own reports are due.",
            |call: ToolCall, _: NoArgs| async move {
                let v = Viewer::of_call(&call);
                targets::summary_of(&call.state.records, &call.org, &v).await
            },
        )
        .for_members(),
        McpTool::write(
            "assign_team_target",
            "Sets somebody's goals for a month and mails them. One target a person and month.",
            |call: ToolCall, n: NewTarget| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                let t = targets::assign_of(r, &call.org, &v, n).await?;
                let link = crate::routes::portal_link(&call.state, &call.org);
                target_reminders::announce(r, &call.org, &t.body, &link).await;
                targets::shown(r, &call.org, &v, &t).await
            },
        ),
        McpTool::write(
            "update_team_target",
            "Replaces the goals and notes of a target nobody reported on yet. Read it first and send all goals.",
            |call: ToolCall, a: ChangeArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                let t = targets::change_of(r, &call.org, &v, &a.target_id, a.change).await?;
                targets::shown(r, &call.org, &v, &t).await
            },
        ),
        McpTool::write(
            "report_on_my_target",
            "Sends the caller's own report on their target: how much is done and what was achieved. Until it is reviewed, sending it again replaces it.",
            |call: ToolCall, a: ReportArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                let t = targets::report_of(r, &call.org, &v, &a.target_id, a.report).await?;
                targets::shown(r, &call.org, &v, &t).await
            },
        )
        .for_members(),
        McpTool::write(
            "review_team_target",
            "Reviews a reported target and closes the month. The percent counts in the end.",
            |call: ToolCall, a: ReviewArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                let t = targets::review_of(r, &call.org, &v, &a.target_id, a.review).await?;
                targets::shown(r, &call.org, &v, &t).await
            },
        ),
        McpTool::write(
            "reopen_team_target",
            "Takes a review back, so that the person may correct the report. Say why.",
            |call: ToolCall, a: AgainArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                let again = Again {
                    version: a.version,
                    reason: a.why,
                };
                let t = targets::reopen_of(r, &call.org, &v, &a.target_id, again).await?;
                targets::shown(r, &call.org, &v, &t).await
            },
        ),
        McpTool::write(
            "delete_team_target",
            "Deletes a target with its report and review. It cannot be taken back.",
            |call: ToolCall, a: IdArgs| async move {
                let v = Viewer::of_call(&call);
                targets::remove_of(&call.state.records, &call.org, &v, &a.id).await
            },
        )
        .confirmed(),
        McpTool::read(
            "get_target_reminders",
            "When people are reminded to report on their target.",
            |call: ToolCall, _: NoArgs| async move {
                Ok(target_reminders::load(&call.state.records.db, &call.org).await?)
            },
        ),
        McpTool::write(
            "set_target_reminders",
            "Sets whether people are reminded, and on how many days before and after the month ends.",
            |call: ToolCall, r: Reminders| async move {
                let v = Viewer::of_call(&call);
                targets::save_settings_of(&call.state.records, &call.org, &v, r).await
            },
        ),
    ]
}

fn planning() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_growth_models",
            "The models of the growth planner: their inputs, formulas and charts. Three come ready, the others are the organization's own.",
            |call: ToolCall, _: NoArgs| async move {
                let v = Viewer::of_call(&call);
                planner::models_of(&call.state.records.db, &call.org, &v).await
            },
        )
        .for_members(),
        McpTool::read(
            "calculate_growth",
            "Calculates a model with the given inputs, without saving anything.",
            |call: ToolCall, s: Sum| async move {
                planner::calculate_of(&call.state.records.db, &call.org, s).await
            },
        )
        .for_members(),
        McpTool::read(
            "list_growth_plans",
            "The saved growth plans with their main figures.",
            |call: ToolCall, _: NoArgs| async move {
                let v = Viewer::of_call(&call);
                planner::plans_of(&call.state.records.db, &call.org, &v).await
            },
        )
        .for_members(),
        McpTool::read(
            "get_growth_plan",
            "One saved plan with its inputs, results and charts.",
            |call: ToolCall, a: IdArgs| async move {
                let v = Viewer::of_call(&call);
                planner::plan_of(&call.state.records.db, &call.org, &v, &a.id).await
            },
        )
        .for_members(),
        McpTool::write(
            "save_growth_plan",
            "Saves a plan for everybody in the organization's Analytics, or changes one its maker, an owner or an admin asks to change.",
            |call: ToolCall, a: PlanArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                planner::save_plan(r, &call.org, &v, a.plan_id.as_deref(), a.plan).await
            },
        )
        .for_members(),
        McpTool::write(
            "delete_growth_plan",
            "Deletes a saved plan. It cannot be taken back.",
            |call: ToolCall, a: IdArgs| async move {
                let v = Viewer::of_call(&call);
                planner::drop_plan(&call.state.records, &call.org, &v, &a.id).await
            },
        )
        .for_members()
        .confirmed(),
        McpTool::write(
            "save_growth_model",
            "Saves a model of the organization's own. Saved plans keep the model they were made with.",
            |call: ToolCall, a: ModelArgs| async move {
                let v = Viewer::of_call(&call);
                let r = &call.state.records;
                planner::save_model(r, &call.org, &v, a.model_id.as_deref(), a.body).await
            },
        ),
        McpTool::write(
            "delete_growth_model",
            "Deletes one of the organization's own models. Saved plans keep working.",
            |call: ToolCall, a: IdArgs| async move {
                let v = Viewer::of_call(&call);
                planner::drop_model(&call.state.records, &call.org, &v, &a.id).await
            },
        )
        .confirmed(),
    ]
}

pub fn tools() -> Vec<McpTool> {
    let mut all = people();
    all.extend(planning());
    all
}
