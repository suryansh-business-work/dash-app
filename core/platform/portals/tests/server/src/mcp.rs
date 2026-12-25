//! MCP tools of Tests: what the pages do, through the same functions. Reads answer what a page shows; writes need a
//! reason; deleting a run and revoking a token also need `confirm: true`.

use crate::bugs::NewBug;
use crate::case_files::{self, Delete};
use crate::errors::{self, ScreenQuery};
use crate::manual::{self, Assign, Executed, NewRun};
use crate::routes::{Failure, raise};
use crate::runs::{self, Pick, TestQuery};
use crate::settings::{self, Save, Settings};
use crate::steps::Mark;
use crate::tokens::{self, NewToken};
use crate::util::Who;
use crate::{bug_page, case_log, code, confidence, desk, load, overview, scenarios, tickets};
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;
use serde_json::json;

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
args!(QualityArgs {
    /// A project's id; leave out for every project.
    #[serde(default)]
    project: String,
});
args!(PickArgs {
    /// The project's id.
    project: String,
    /// One of this organization's kinds of automated test; leave out for all.
    #[serde(default)]
    kind: String,
    /// Leave out for every branch.
    #[serde(default)]
    branch: String,
    /// Trend only: how many days back, 30 by default.
    #[serde(default)]
    days: Option<i64>,
});
args!(ScreensArgs {
    /// An app's name; leave out for every app.
    #[serde(default)]
    app: String,
    /// Only screens a part of which stopped working.
    #[serde(default)]
    crashed: bool,
    /// How many days back, 30 by default.
    #[serde(default)]
    days: Option<i64>,
});
args!(RunArgs {
    /// The run's id.
    run: String,
});
args!(TestsArgs {
    /// The run's id.
    run: String,
    /// failed, passed, skipped or flaky; leave out for all.
    #[serde(default)]
    status: String,
    /// Words in the name, suite or message.
    #[serde(default)]
    q: String,
    /// The slowest first.
    #[serde(default)]
    slowest: bool,
    /// From 1; 50 tests a page.
    #[serde(default)]
    page: u64,
});
args!(CompareArgs {
    /// The run's id.
    run: String,
    /// The run to compare it with; leave out for the one before it on its branch.
    #[serde(default)]
    with: Option<String>,
});
args!(HistoryArgs {
    /// The project's id.
    project: String,
    /// The test's `key`, as the other tools answer it.
    test: String,
});
args!(CaseArgs {
    /// The test case's id.
    case: String,
});
args!(BugPageArgs {
    /// The bug's id.
    bug: String,
});
args!(DeleteCaseArgs {
    /// The test case's id.
    case: String,
    /// The version of the case you saw; leave out for the case as it is now.
    #[serde(default)]
    version: Option<i64>,
});
args!(CommentArgs {
    /// The test case's id.
    case: String,
    body: String,
});
args!(StartArgs {
    name: String,
    /// The project's id.
    project: String,
    /// A test plan's id: the cases that match it now.
    #[serde(default)]
    plan: String,
    /// The ids of the cases to run; leave out `plan`, `cases` and `failedOf` for every case of the project.
    #[serde(default)]
    cases: Vec<String>,
    /// An earlier manual run's id: what failed or was blocked there, again.
    #[serde(default)]
    failed_of: String,
    /// One of this organization's environments.
    #[serde(default)]
    environment: String,
    /// The version that is tested.
    #[serde(default)]
    build: String,
    /// YYYY-MM-DD.
    #[serde(default)]
    due_date: String,
    #[serde(default)]
    notes: String,
    /// A colleague's email who runs every case.
    #[serde(default)]
    assignee: String,
});
args!(AssignArgs {
    /// The manual run's id.
    run: String,
    /// The ids of the case results; leave out for every case nobody has run yet.
    #[serde(default)]
    results: Vec<String>,
    /// A colleague's email, or "" for nobody.
    assignee: String,
});
args!(RecordArgs {
    /// The case result's id, from tests_get_manual_run.
    result: String,
    /// One per step, in order.
    #[serde(default)]
    marks: Option<Vec<Mark>>,
    /// passed, failed, blocked, skipped, in-progress or untested; leave out to take it from the marks.
    #[serde(default)]
    status: Option<String>,
    /// What went wrong; needed for failed and blocked unless a step says it.
    #[serde(default)]
    note: Option<String>,
});
args!(BugArgs {
    /// The automated run's id, with `test`.
    #[serde(default)]
    run: String,
    /// The failing test's `key`.
    #[serde(default)]
    test: String,
    /// Or the case result's id of a manual run.
    #[serde(default)]
    result: String,
    /// Leave out for one made from the failure.
    #[serde(default)]
    title: String,
    /// low, medium (default), high or critical.
    #[serde(default)]
    severity: String,
    /// A colleague's email.
    #[serde(default)]
    assignee: String,
    #[serde(default)]
    description: String,
});
args!(TokensArgs {
    /// A project's id; leave out for every project.
    #[serde(default)]
    project: Option<String>,
});
args!(NewTokenArgs {
    /// The project's id.
    project: String,
    /// What it is for, such as "GitHub Actions".
    name: String,
    /// Days until it stops working; leave out for never.
    #[serde(default)]
    expires_in_days: Option<i64>,
});
args!(TokenArgs {
    /// The token's id, from tests_list_ci_tokens.
    token: String,
});
args!(SettingsArgs {
    /// Every setting, as tests_get_settings answers them.
    settings: Settings,
    /// The `version` you read.
    expected_version: i64,
});

impl PickArgs {
    fn pick(self) -> Pick {
        Pick {
            project: self.project,
            kind: self.kind,
            branch: self.branch,
        }
    }
}

fn who(call: &ToolCall) -> Who {
    Who::operator(&call.actor.email)
}

pub fn tools() -> Vec<McpTool> {
    let mut all = automated();
    all.extend(lately());
    all.extend(by_hand());
    all.extend(setup());
    all.extend(crate::platform_mcp::tools());
    all
}

fn automated() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "tests_release_confidence",
            "Can a project be released? Its score from 0 to 100, each signal behind it, and what stands in the way.",
            |call: ToolCall, a: QualityArgs| async move {
                let r = &call.state.records;
                if a.project.is_empty() {
                    confidence::of_all(r, &call.org).await
                } else {
                    confidence::of_project(r, &call.org, &a.project).await
                }
            },
        ),
        McpTool::read(
            "tests_get_run",
            "One automated test run: its figures, metrics, coverage by file, results by suite and the run before it. Find runs with list_records of test-runs.",
            |call: ToolCall, a: RunArgs| async move {
                runs::detail(&call.state.records, &call.org, &a.run).await
            },
        ),
        McpTool::read(
            "tests_list_run_tests",
            "The tests of one automated run, with the message of each failure and the bug it already has.",
            |call: ToolCall, a: TestsArgs| async move {
                let q = TestQuery {
                    status: a.status,
                    q: a.q,
                    slowest: a.slowest,
                    page: a.page,
                    ..TestQuery::default()
                };
                runs::page(&call.state.records, &call.org, &a.run, &q).await
            },
        ),
        McpTool::read(
            "tests_compare_runs",
            "What changed between two automated runs: new failures, fixed, still failing, added, removed and slower tests.",
            |call: ToolCall, a: CompareArgs| async move {
                runs::compare(&call.state.records, &call.org, &a.run, a.with.as_deref()).await
            },
        ),
        McpTool::read(
            "tests_flaky",
            "Tests that sometimes fail in a project's newest 50 runs, the worst first.",
            |call: ToolCall, a: PickArgs| async move {
                runs::flaky(&call.state.records, &call.org, &a.pick()).await
            },
        ),
        McpTool::read(
            "tests_history",
            "The newest 50 results of one automated test, and its bug.",
            |call: ToolCall, a: HistoryArgs| async move {
                runs::history(&call.state.records, &call.org, &a.project, &a.test).await
            },
        ),
        McpTool::read(
            "tests_trend",
            "Pass rate, duration and coverage of a project's runs over time, oldest first.",
            |call: ToolCall, a: PickArgs| async move {
                let days = a.days.unwrap_or(30);
                let items = runs::trend(&call.state.records, &call.org, &a.pick(), days).await?;
                Ok(json!({ "items": items }))
            },
        ),
        McpTool::write(
            "tests_delete_run",
            "Delete an automated run with its test results. Bugs it raised stay.",
            |call: ToolCall, a: RunArgs| async move {
                runs::remove_by(&call.state.records, &call.org, &who(&call), &a.run).await
            },
        )
        .confirmed(),
        McpTool::write(
            "tests_raise_bug",
            "Raise a bug for a failing automated test (`run` and `test`) or a failed case of a manual run (`result`). Answers the bug the failure already has instead of a second one.",
            |call: ToolCall, a: BugArgs| async move {
                let input = NewBug {
                    test: a.test,
                    title: a.title,
                    severity: a.severity,
                    assignee: a.assignee,
                    description: a.description,
                };
                let of = if a.result.is_empty() {
                    Failure::Test(&a.run)
                } else {
                    Failure::Case(&a.result)
                };
                raise(&call.state.records, &call.org, &who(&call), of, &input).await
            },
        ),
    ]
}

fn lately() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "tests_overview",
            "The last seven days over every project: passed and failed runs, open bugs, screens that stopped working, open manual runs and the code scanner's gates.",
            |call: ToolCall, _: NoArgs| async move {
                overview::page(&call.state.records, &call.org).await
            },
        ),
        McpTool::read(
            "tests_error_screens",
            "The screens of the organization's apps that had errors, the most first, with each error, how often, how many people, and its bug. Told by the Logs portal.",
            |call: ToolCall, a: ScreensArgs| async move {
                let q = ScreenQuery {
                    app: a.app,
                    crashed: a.crashed,
                    days: a.days.unwrap_or(30),
                };
                errors::screens(&call.state.records, &call.org, &q).await
            },
        ),
        McpTool::read(
            "tests_scenarios",
            "Every automated test of a project with its last result, how often it ran and failed, its bug and the manual case that says the same.",
            |call: ToolCall, a: PickArgs| async move {
                scenarios::list(&call.state.records, &call.org, &a.pick()).await
            },
        ),
        McpTool::read(
            "tests_figures",
            "The figures the runs of a project sent, such as p95Ms of a load test, run by run, oldest first.",
            |call: ToolCall, a: PickArgs| async move {
                let days = a.days.unwrap_or(30);
                load::figures(&call.state.records, &call.org, &a.pick(), days).await
            },
        ),
        McpTool::read(
            "tests_api_speed",
            "Each address of a project's API in the newest load test that measured them: calls, errors and times, beside the one before.",
            |call: ToolCall, a: PickArgs| async move {
                load::speed(&call.state.records, &call.org, &a.pick()).await
            },
        ),
        McpTool::read(
            "tests_code_quality",
            "What the code scanner found in a project: the gate, bugs, security, duplicated code and the worst findings, with the reports before it.",
            |call: ToolCall, a: PickArgs| async move {
                code::of_project(&call.state.records, &call.org, &a.project, &a.branch).await
            },
        ),
    ]
}

fn by_hand() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "tests_get_case",
            "One manual test case: its steps, how it went in manual runs, its bugs, its automated test and the comments.",
            |call: ToolCall, a: CaseArgs| async move {
                desk::case(&call.state.records, &call.org, &a.case).await
            },
        ),
        McpTool::read(
            "tests_case_changes",
            "Who changed what on a test case, newest first.",
            |call: ToolCall, a: CaseArgs| async move {
                case_log::list(&call.state.records, &call.org, &a.case).await
            },
        ),
        McpTool::read(
            "tests_get_bug",
            "One bug's page: how often it was seen in each environment, how many people it touched, the kind of device it was seen on last, the stack of its error and how its status changed.",
            |call: ToolCall, a: BugPageArgs| async move {
                bug_page::page(&call.state.records, &call.org, &a.bug).await
            },
        ),
        McpTool::write(
            "tests_make_ticket",
            "Ask for a ticket on the Time Tracker's board for a bug. Its key and address are on the bug a moment later (`tests_get_bug`). A bug has one ticket: one that has it is answered as it is.",
            |call: ToolCall, a: BugPageArgs| async move {
                let who = who(&call);
                let bug = tickets::want(&call.state.records, &call.org, &who, &a.bug).await?;
                Ok(bug.json())
            },
        ),
        McpTool::write(
            "tests_delete_case",
            "Delete a test case and the files uploaded to it (pictures and documents). A file another case or bug also holds stays. The reason you give is kept with the deletion and told to the Uploads portal.",
            |call: ToolCall, a: DeleteCaseArgs| async move {
                let input = Delete { reason: call.reason.clone().unwrap_or_default(), version: a.version };
                case_files::delete(&call.state.records, &call.org, &who(&call), &a.case, &input).await
            },
        )
        .confirmed(),
        McpTool::read(
            "tests_case_deletions",
            "Which test cases were deleted lately, why, by whom, and which files went with them.",
            |call: ToolCall, _: NoArgs| async move {
                case_files::list(&call.state.records, &call.org, 50).await
            },
        ),
        McpTool::write(
            "tests_comment_case",
            "Add a comment to a test case.",
            |call: ToolCall, a: CommentArgs| async move {
                desk::add_comment(
                    &call.state.records,
                    &call.org,
                    &who(&call),
                    &a.case,
                    &a.body,
                )
                .await
            },
        ),
        McpTool::write(
            "tests_start_manual_run",
            "Start a manual run from a plan, chosen cases, what failed in an earlier run, or every case of a project.",
            |call: ToolCall, a: StartArgs| async move {
                let new = NewRun {
                    name: a.name,
                    project: a.project,
                    plan: a.plan,
                    cases: a.cases,
                    failed_of: a.failed_of,
                    environment: a.environment,
                    build: a.build,
                    due_date: a.due_date,
                    notes: a.notes,
                    assignee: a.assignee,
                };
                manual::start(&call.state.records, &call.org, &who(&call), &new).await
            },
        ),
        McpTool::read(
            "tests_get_manual_run",
            "A manual run with every case, its steps and results, and the report by suite, priority and person.",
            |call: ToolCall, a: RunArgs| async move {
                manual::detail(&call.state.records, &call.org, &a.run).await
            },
        ),
        McpTool::write(
            "tests_assign_cases",
            "Give cases of a manual run to a colleague.",
            |call: ToolCall, a: AssignArgs| async move {
                let input = Assign {
                    results: a.results,
                    assignee: a.assignee,
                };
                manual::assign(&call.state.records, &call.org, &who(&call), &a.run, &input).await
            },
        ),
        McpTool::write(
            "tests_record_result",
            "Save what happened when a case was run by hand, step by step or as a whole.",
            |call: ToolCall, a: RecordArgs| async move {
                let input = Executed {
                    marks: a.marks,
                    status: a.status,
                    note: a.note,
                    ..Executed::default()
                };
                manual::record(
                    &call.state.records,
                    &call.org,
                    &who(&call),
                    &a.result,
                    &input,
                )
                .await
            },
        ),
        McpTool::write(
            "tests_finish_manual_run",
            "Finish a manual run. Cases nobody ran stay \"not run\" in its report.",
            |call: ToolCall, a: RunArgs| async move {
                manual::finish(&call.state.records, &call.org, &who(&call), &a.run, true).await
            },
        ),
        McpTool::write(
            "tests_reopen_manual_run",
            "Open a finished manual run again.",
            |call: ToolCall, a: RunArgs| async move {
                manual::finish(&call.state.records, &call.org, &who(&call), &a.run, false).await
            },
        ),
        McpTool::write(
            "tests_delete_manual_run",
            "Delete a manual run with its results. Bugs raised from it stay.",
            |call: ToolCall, a: RunArgs| async move {
                manual::remove(&call.state.records, &call.org, &who(&call), &a.run).await
            },
        )
        .confirmed(),
    ]
}

fn setup() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "tests_list_ci_tokens",
            "The tokens a CI sends results with: what each is for, and when it was last used. Never the secret.",
            |call: ToolCall, a: TokensArgs| async move {
                let items =
                    tokens::list(&call.state.records, &call.org, a.project.as_deref()).await?;
                Ok(json!({ "items": items }))
            },
        ),
        McpTool::write(
            "tests_create_ci_token",
            "Make a token for one project's CI. The answer is the only time its secret is shown: give it to the user to keep in the CI's secrets.",
            |call: ToolCall, a: NewTokenArgs| async move {
                let new = NewToken {
                    project: a.project,
                    name: a.name,
                    expires_in_days: a.expires_in_days,
                };
                tokens::create(&call.state.records, &call.org, &who(&call), &new).await
            },
        ),
        McpTool::write(
            "tests_revoke_ci_token",
            "Stop a token from working, at once and for good.",
            |call: ToolCall, a: TokenArgs| async move {
                tokens::revoke(&call.state.records, &call.org, &who(&call), &a.token).await
            },
        )
        .confirmed(),
        McpTool::read(
            "tests_get_settings",
            "How release confidence is scored, whether failures raise bugs by themselves, and how long runs are kept.",
            |call: ToolCall, _: NoArgs| async move {
                settings::get(&call.state.records, &call.org).await
            },
        ),
        McpTool::write(
            "tests_save_settings",
            "Change how release confidence is scored, automatic bugs or how long runs are kept. Send every setting.",
            |call: ToolCall, a: SettingsArgs| async move {
                let input = Save {
                    settings: a.settings,
                    version: a.expected_version,
                };
                settings::save(&call.state.records, &call.org, &who(&call), &input).await
            },
        ),
    ]
}
