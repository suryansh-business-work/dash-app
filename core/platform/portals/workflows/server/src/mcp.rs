//! MCP tools of the Workflows portal: the same functions as the routes, for an AI client. An AI client is no person
//! with rights in the other portals, so it cannot make a workflow live; its runs act for whoever did.

use crate::approvals::{self, Verdict};
use crate::builder;
use crate::drawing::Drawing;
use crate::flows::{self, Details, Who};
use crate::improve;
use crate::insights::{self, RunQuery};
use crate::runs;
use crate::schedules::{self, Wanted};
use crate::settings;
use crate::templates::{self, TEMPLATES};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::{McpTool, ToolCall};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WorkflowArgs {
    /// The workflow's id.
    workflow: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdeaArgs {
    workflow: String,
    /// The idea's id (list_workflow_ideas).
    idea: String,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct FigureArgs {
    /// A workflow's id for its own figures; empty for the whole organization.
    workflow: String,
    /// How many days back (30 by default).
    days: Option<i64>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct CreateArgs {
    name: String,
    description: String,
    /// What it should achieve, in one line.
    goal: String,
    /// The id of a template (list_workflow_templates), instead of a drawing.
    template: String,
    /// The drawing: nodes, edges, inputs, starts and limits, as get_workflow shows one.
    drawing: Map<String, Value>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DrawingArgs {
    workflow: String,
    /// The version it was changed from (revision in get_workflow).
    base: i64,
    drawing: Map<String, Value>,
    /// What changed, in a few words.
    #[serde(default)]
    note: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DrawArgs {
    /// What should happen, in plain words.
    request: String,
    /// The id of a workflow to change; empty for a new drawing. Nothing is saved either way.
    #[serde(default)]
    workflow: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RestoreArgs {
    workflow: String,
    /// The version to bring back (list_workflow_versions).
    number: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RunArgs {
    workflow: String,
    /// The values the run asks for, by key.
    #[serde(default)]
    inputs: Map<String, Value>,
    /// Try the latest version: nothing is sent or changed outside.
    #[serde(default)]
    test: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RunIdArgs {
    /// The run's id.
    run: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ControlArgs {
    run: String,
    /// pause, resume, stop, retry (from the failed step), rerun (a new run with the same inputs) or undo (puts back
    /// what the run changed or deleted in other portals).
    action: String,
    /// For undo: delete the records the run created too (they can be brought back from the portal's bin).
    #[serde(default)]
    delete_created: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RateArgs {
    run: String,
    /// 1 to 5, or 0 to take the rating back.
    stars: i32,
    #[serde(default)]
    comment: String,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct ApprovalsArgs {
    /// open (default) or closed.
    status: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DecideArgs {
    /// The question's id (list_workflow_approvals).
    approval: String,
    /// The key of one of its answers.
    choice: String,
    #[serde(default)]
    comment: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewArgs {
    /// The decision's record id (module decisions).
    decision: String,
    verdict: Verdict,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ScheduleArgs {
    /// The schedule to change; empty for a new one.
    #[serde(default)]
    id: String,
    schedule: Wanted,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ScheduleIdArgs {
    /// The schedule's id.
    schedule: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PauseArgs {
    /// true stops every workflow where it is; false lets them go on.
    paused: bool,
}

/// An AI client works for the whole organization.
fn client(c: &ToolCall) -> Who {
    Who {
        email: c.actor.email.clone(),
        platform: true,
        manager: true,
    }
}

fn read_drawing(v: Map<String, Value>) -> ApiResult<Drawing> {
    serde_json::from_value(Value::Object(v))
        .map_err(|e| ApiError::bad_request(format!("The drawing cannot be read: {e}")))
}

async fn figures(c: ToolCall, a: FigureArgs) -> ApiResult<Value> {
    let (r, days) = (&c.state.records, a.days.unwrap_or(30));
    if a.workflow.is_empty() {
        return insights::dashboard(r, &c.org, &client(&c), days, 0).await;
    }
    insights::figures(r, &c.org, &a.workflow, days).await
}

async fn draw(c: ToolCall, a: DrawArgs) -> ApiResult<Value> {
    let r = &c.state.records;
    let mut current = None;
    if !a.workflow.is_empty() {
        flows::find(r, &c.org, &a.workflow).await?;
        current = Some(flows::latest(r, &c.org, &a.workflow).await?.drawing);
    }
    builder::build(r, &c.org, &c.actor.email, &a.request, current.as_ref()).await
}

async fn create(c: ToolCall, a: CreateArgs) -> ApiResult<Value> {
    let who = client(&c);
    let mut details = Details {
        name: a.name,
        description: a.description,
        goal: a.goal,
        ..Details::default()
    };
    let (drawing, made_with) = if !a.template.is_empty() {
        let t = templates::find(&a.template)
            .ok_or_else(|| ApiError::not_found("This template does not exist."))?;
        if details.name.is_empty() {
            details.name.clone_from(&t.name);
        }
        details.category.clone_from(&t.category);
        (t.drawing.clone(), "template")
    } else if a.drawing.is_empty() {
        (Drawing::blank(), "blank")
    } else {
        (read_drawing(a.drawing)?, "ai")
    };
    let w = flows::create(&c.state.records, &c.org, &who, details, drawing, made_with).await?;
    flows::get(&c.state.records, &c.org, &who, &w.id).await
}

async fn run(c: ToolCall, a: RunArgs) -> ApiResult<Value> {
    let given = Value::Object(a.inputs);
    let (r, who) = (&c.state.records, client(&c));
    Ok(flows::run(r, &c.org, &who, &a.workflow, &given, a.test)
        .await?
        .line())
}

async fn control(c: ToolCall, a: ControlArgs) -> ApiResult<Value> {
    let (r, org, who) = (&c.state.records, &c.org, client(&c));
    match a.action.as_str() {
        "pause" => runs::pause(r, org, &a.run).await,
        "resume" => runs::resume(r, org, &a.run).await,
        "stop" => runs::stop(r, org, &a.run, &who.email).await,
        "retry" => runs::retry(r, org, &a.run).await,
        "rerun" => {
            let old = runs::find(r, org, &a.run).await?;
            let again = flows::run(r, org, &who, &old.workflow, &old.inputs, old.test).await?;
            Ok(again.line())
        }
        "undo" => Ok(
            runs::undo(r, org, &a.run, &who.email, who.platform, a.delete_created)
                .await?
                .line(),
        ),
        other => Err(ApiError::bad_request(format!(
            "\"{other}\" is not an action."
        ))),
    }
}

async fn pause_all(c: ToolCall, a: PauseArgs) -> ApiResult<Value> {
    let r = &c.state.records;
    let runs = if a.paused {
        runs::pause_all(r, &c.org, &c.actor.email).await?
    } else {
        runs::resume_all(r, &c.org).await?
    };
    Ok(json!({ "paused": a.paused, "runs": runs }))
}

pub fn tools() -> Vec<McpTool> {
    let mut all = drawing_tools();
    all.extend(idea_tools());
    all.extend(running_tools());
    all
}

fn idea_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_workflow_ideas",
            "AI's ideas to improve a workflow: what, why, how much it matters, and whether it was used.",
            |c: ToolCall, a: WorkflowArgs| async move {
                improve::list(&c.state.records, &c.org, &a.workflow).await
            },
        ),
        McpTool::write(
            "suggest_workflow_ideas",
            "Asks AI what would make a workflow better, from its runs of the last 30 days. Changes nothing in the workflow.",
            |c: ToolCall, a: WorkflowArgs| async move {
                improve::ask(&c.state.records, &c.org, &client(&c), &a.workflow).await
            },
        ),
        McpTool::write(
            "apply_workflow_idea",
            "Draws an idea into the workflow as a new version. It does not run until a person makes that version live.",
            |c: ToolCall, a: IdeaArgs| async move {
                improve::apply(&c.state.records, &c.org, &client(&c), &a.workflow, &a.idea).await
            },
        ),
        McpTool::write(
            "dismiss_workflow_idea",
            "Puts an idea aside.",
            |c: ToolCall, a: IdeaArgs| async move {
                improve::dismiss(&c.state.records, &c.org, &client(&c), &a.workflow, &a.idea).await
            },
        ),
    ]
}

fn drawing_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "workflow_figures",
            "How workflows did: runs, successes, failures, AI tokens, records changed, and per step for one workflow.",
            figures,
        ),
        McpTool::read(
            "list_workflows",
            "Every workflow with its status and how it did in the last 30 days.",
            |c: ToolCall, _: NoArgs| async move {
                flows::list(&c.state.records, &c.org, &client(&c)).await
            },
        ),
        McpTool::read(
            "get_workflow",
            "A workflow with its latest drawing, what is wrong with it, and which version is live.",
            |c: ToolCall, a: WorkflowArgs| async move {
                flows::get(&c.state.records, &c.org, &client(&c), &a.workflow).await
            },
        ),
        McpTool::read(
            "workflow_building_blocks",
            "What a drawing can hold: the kinds of step with their fields and exits, ways to compare, records and events.",
            |c: ToolCall, _: NoArgs| async move { insights::catalog(&c.state.records, &c.org).await },
        ),
        McpTool::read(
            "list_workflow_templates",
            "Ready-made workflows to start from.",
            |_: ToolCall, _: NoArgs| async move { Ok(json!({ "items": &*TEMPLATES })) },
        ),
        McpTool::read(
            "draw_workflow",
            "Draws a workflow from plain words, or changes one, and answers the drawing with its problems. Saves nothing: use create_workflow or save_workflow_drawing.",
            draw,
        ),
        McpTool::write(
            "create_workflow",
            "Creates a draft from a template or a drawing. An owner or admin makes it live in the portal.",
            create,
        ),
        McpTool::write(
            "save_workflow_drawing",
            "Saves a changed drawing as the next version. The live version stays as it is.",
            |c: ToolCall, a: DrawingArgs| async move {
                let (r, who, d) = (&c.state.records, client(&c), read_drawing(a.drawing)?);
                flows::save_drawing(r, &c.org, &who, &a.workflow, a.base, d, &a.note).await
            },
        ),
        McpTool::read(
            "list_workflow_versions",
            "Every saved version of a workflow.",
            |c: ToolCall, a: WorkflowArgs| async move {
                flows::revisions(&c.state.records, &c.org, &a.workflow).await
            },
        ),
        McpTool::write(
            "restore_workflow_version",
            "Brings an older version back as the newest one. The live version stays as it is.",
            |c: ToolCall, a: RestoreArgs| async move {
                flows::restore(&c.state.records, &c.org, &client(&c), &a.workflow, a.number).await
            },
        ),
        McpTool::write(
            "pause_workflow",
            "Takes a live workflow down: it starts no new runs. An owner or admin makes it live again in the portal.",
            |c: ToolCall, a: WorkflowArgs| async move {
                flows::take_down(&c.state.records, &c.org, &client(&c), &a.workflow).await
            },
        )
        .confirmed(),
        McpTool::write(
            "delete_workflow",
            "Deletes a workflow that is not live, with its schedules. Its runs stay until they are cleaned up.",
            |c: ToolCall, a: WorkflowArgs| async move {
                flows::remove(&c.state.records, &c.org, &client(&c), &a.workflow).await
            },
        )
        .confirmed(),
    ]
}

fn running_tools() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "run_workflow",
            "Runs a live workflow now, for whoever made it live; or tests the latest version, which sends and changes nothing.",
            run,
        )
        .confirmed(),
        McpTool::read(
            "list_workflow_runs",
            "Runs, newest first, by workflow, status and what started them.",
            |c: ToolCall, a: RunQuery| async move {
                insights::runs(&c.state.records, &c.org, &client(&c), &a).await
            },
        ),
        McpTool::read(
            "get_workflow_run",
            "A run with every step: what it got, what it gave, how long it took and what went wrong.",
            |c: ToolCall, a: RunIdArgs| async move {
                let run = runs::find(&c.state.records, &c.org, &a.run).await?;
                runs::detail(&c.state.records, &run, &client(&c)).await
            },
        ),
        McpTool::write(
            "control_workflow_run",
            "Pauses, resumes, stops, retries, repeats or undoes a run. An undo puts back what the run changed or deleted; delete_created also deletes what it created.",
            control,
        )
        .confirmed(),
        McpTool::write(
            "rate_workflow_run",
            "Says how useful a finished run was, with one to five stars.",
            |c: ToolCall, a: RateArgs| async move {
                let (r, by) = (&c.state.records, &c.actor.email);
                runs::rate(r, &c.org, &a.run, a.stars, &a.comment, by).await
            },
        ),
        McpTool::read(
            "list_workflow_approvals",
            "Questions runs ask people, with who may answer and until when.",
            |c: ToolCall, a: ApprovalsArgs| async move {
                approvals::list(&c.state.records, &c.org, &client(&c), &a.status).await
            },
        ),
        McpTool::write(
            "answer_workflow_approval",
            "Answers a question of a run. The run goes on at once, so ask the person first.",
            |c: ToolCall, a: DecideArgs| async move {
                let (r, who) = (&c.state.records, client(&c));
                approvals::decide(r, &c.org, &who, &a.approval, &a.choice, &a.comment).await
            },
        )
        .confirmed(),
        McpTool::write(
            "review_ai_decision",
            "Says whether a decision of the AI was right, with a lesson for the next ones.",
            |c: ToolCall, a: ReviewArgs| async move {
                let (r, who) = (&c.state.records, client(&c));
                approvals::review(r, &c.org, &who, &a.decision, &a.verdict).await
            },
        ),
        McpTool::read(
            "list_workflow_schedules",
            "Schedules with their next and last run.",
            |c: ToolCall, _: NoArgs| async move { schedules::list(&c.state.records, &c.org).await },
        ),
        McpTool::write(
            "save_workflow_schedule",
            "Starts a live workflow on a clock, or changes such a schedule.",
            |c: ToolCall, a: ScheduleArgs| async move {
                let id = Some(a.id.as_str()).filter(|i| !i.is_empty());
                let (r, by) = (&c.state.records, &c.actor.email);
                schedules::save(r, &c.org, id, a.schedule, by).await
            },
        ),
        McpTool::write(
            "delete_workflow_schedule",
            "Deletes a schedule.",
            |c: ToolCall, a: ScheduleIdArgs| async move {
                schedules::remove(&c.state.records, &c.org, &a.schedule).await
            },
        )
        .confirmed(),
        McpTool::read(
            "workflow_settings",
            "The organization's limits and safety rules for workflows, and whether everything is paused.",
            |c: ToolCall, _: NoArgs| async move {
                settings::get(&c.state.records, &c.org, &client(&c)).await
            },
        ),
        McpTool::write(
            "pause_all_workflows",
            "Stops every workflow and run of the organization where it is, or lets them go on.",
            pause_all,
        )
        .confirmed(),
    ]
}
