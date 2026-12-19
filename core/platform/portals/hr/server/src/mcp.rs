//! The HR desk's MCP tools, next to the engine's generic record tools. They call the same functions as the routes, so
//! the same rules hold. No answer carries pay, bank details, tax numbers, home details or why someone is on leave:
//! those stay on the desk's pages. Pay and bank accounts are changed there too, not from a tool.

#[path = "mcp_care.rs"]
mod care;
#[path = "mcp_company.rs"]
mod company;
#[path = "mcp_pay.rs"]
mod pay;
#[path = "mcp_reach.rs"]
mod reach;

use crate::routes::analytics;
use crate::routes::desk::desk_overview;
use crate::routes::directory::{self, DirectoryQuery};
use crate::routes::leave::{
    YearQuery, adjust_balance, balances_of_year, cancel_leave, decide_leave,
};
use crate::routes::org::{list_teams, take_seat, take_team};
use crate::routes::payroll::{
    MonthBody, approve_run, drop_run, hold_line, list_runs, prepare_month, read_run, recompute_run,
    release_run, return_run, unhold_line,
};
use crate::routes::people::{
    change_job, hire_person, read_profile, record_exit, rehire_person, undo_exit,
};
use crate::routes::shares;
use crate::rules::input::{
    AccountInput, Decision, ExitInput, HireInput, JobInput, LeaveAdjustInput, RehireInput, Said,
};
use portal_engine::error::ApiError;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use portal_engine::seal::Sealer;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const EMPLOYEE: [&str; 17] = [
    "name",
    "email",
    "employeeCode",
    "jobTitle",
    "department",
    "manager",
    "managerEmail",
    "location",
    "employmentType",
    "status",
    "joinDate",
    "probationEndDate",
    "noticePeriodDays",
    "resignationDate",
    "exitDate",
    "exitType",
    "eligibleForRehire",
];
const LEAVE: [&str; 14] = [
    "employee",
    "employeeName",
    "leaveType",
    "startDate",
    "endDate",
    "halfDay",
    "days",
    "status",
    "approver",
    "decisionNote",
    "decidedAt",
    "managerDecision",
    "managerBy",
    "managerNote",
];
const HISTORY: [&str; 3] = ["kind", "summary", "effectiveDate"];
const RUN: [&str; 10] = [
    "month",
    "status",
    "payOn",
    "employees",
    "held",
    "blocking",
    "approvedBy",
    "approvedAt",
    "releasedAt",
    "returnNote",
];
const LINE: [&str; 12] = [
    "employee",
    "employeeName",
    "employeeCode",
    "department",
    "payableDays",
    "lopDays",
    "payType",
    "units",
    "held",
    "holdReason",
    "issues",
    "published",
];

/// A record with only the fields named: what is not on the list never leaves.
fn only(record: &Value, keys: &[&str]) -> Value {
    let values: Map<String, Value> = keys
        .iter()
        .filter_map(|k| {
            let v = &record["values"][*k];
            (!v.is_null()).then(|| ((*k).to_owned(), v.clone()))
        })
        .collect();
    json!({ "id": record["id"], "version": record["version"], "values": values })
}

fn only_each(records: &Value, keys: &[&str]) -> Vec<Value> {
    records
        .as_array()
        .map(|all| all.iter().map(|r| only(r, keys)).collect())
        .unwrap_or_default()
}

/// An employee, with whether a salary account is on record instead of the account.
fn person(record: &Value) -> Value {
    let mut out = only(record, &EMPLOYEE);
    out["hasBankAccount"] = json!(record["values"]["bankAccountMasked"].is_string());
    out
}

/// `{ employee }`, and how many reports an exit handed over.
fn person_answer(answer: &Value) -> Value {
    let mut out = json!({ "employee": person(&answer["employee"]) });
    if let Some(n) = answer.get("handedOver") {
        out["handedOver"] = n.clone();
    }
    if let Some(asked) = answer.get("access") {
        out["access"] = asked.clone();
    }
    out
}

/// `{ run, lines, stale }` without an amount in it.
fn run_answer(answer: &Value) -> Value {
    let mut out = json!({ "run": only(&answer["run"], &RUN) });
    if answer.get("lines").is_some() {
        out["lines"] = json!(only_each(&answer["lines"], &LINE));
    }
    if answer.get("line").is_some() {
        out["line"] = only(&answer["line"], &LINE);
    }
    if let Some(stale) = answer.get("stale") {
        out["changedSinceWorkedOut"] = stale.clone();
    }
    out
}

fn said(text: Option<String>) -> Said {
    Said {
        reason: text.clone(),
        note: text,
    }
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct EmployeeArgs {
    /// The employee's id (an `employees` record).
    employee_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct FindArgs {
    /// Part of a name, code, email, job title or department. Omit for everyone.
    #[serde(default)]
    search: Option<String>,
    /// onboarding, active, on-notice or exited.
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    department: Option<String>,
    /// The name of a team.
    #[serde(default)]
    team: Option<String>,
    /// An `employees.employmentType` value, e.g. "full-time".
    #[serde(default)]
    employment_type: Option<String>,
    /// Only the people who report to this employee (their id).
    #[serde(default)]
    manager_id: Option<String>,
    /// name (default), employeeCode, jobTitle, department, employmentType, joinDate or status.
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    descending: bool,
    /// From 1.
    #[serde(default)]
    page: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct AnalyticsArgs {
    /// 30, 90 (default), 180 or 365.
    #[serde(default)]
    days: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ShareArgs {
    /// The team's id (a `team-structures` record).
    team_id: String,
    /// Who the link is for.
    #[serde(default)]
    label: Option<String>,
    /// true also shows each seat's key results and measures.
    #[serde(default)]
    scorecard: bool,
    /// Days until it stops working (1 to 365). Omit for a link that works until it is stopped.
    #[serde(default)]
    expires_in_days: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ShareIdArgs {
    /// The link's id, from list_team_shares.
    share_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct SeatArgs {
    /// The seat's id (a `team-seats` record).
    seat_id: String,
    /// true also removes every seat under it.
    #[serde(default)]
    with_team: bool,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct TeamArgs {
    /// The team's id (a `team-structures` record).
    team_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct HireArgs {
    name: String,
    /// Work email; they open the Employee portal with it.
    email: String,
    job_title: String,
    /// An `employees.employmentType` value, e.g. "full-time".
    employment_type: String,
    /// Day of joining, YYYY-MM-DD.
    join_date: String,
    /// Omit to take the next free code.
    #[serde(default)]
    employee_code: Option<String>,
    #[serde(default)]
    department: Option<String>,
    #[serde(default)]
    location: Option<String>,
    /// Who they report to: an employee's id.
    #[serde(default)]
    manager_id: Option<String>,
    /// Omit to use the probation months of the HR settings.
    #[serde(default)]
    probation_end_date: Option<String>,
    /// Omit to use the notice days of the HR settings.
    #[serde(default)]
    notice_period_days: Option<f64>,
    /// The candidate they were (a `candidates` id): their stage becomes hired and the two records are linked.
    #[serde(default)]
    candidate_id: Option<String>,
    /// Ids of the portals to ask Admin for an account with. Omit when they have one or need none.
    #[serde(default)]
    portals: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct JobArgs {
    employee_id: String,
    /// Why the job changes: promotion, transfer, role-change, manager-change or correction.
    change_reason: String,
    /// The day it applies from, YYYY-MM-DD.
    effective_date: String,
    /// Omit what stays as it is; an empty text clears a department, location or manager.
    #[serde(default)]
    job_title: Option<String>,
    #[serde(default)]
    department: Option<String>,
    #[serde(default)]
    location: Option<String>,
    /// The new manager's employee id.
    #[serde(default)]
    manager_id: Option<String>,
    #[serde(default)]
    employment_type: Option<String>,
    #[serde(default)]
    probation_end_date: Option<String>,
    #[serde(default)]
    notice_period_days: Option<f64>,
    /// A few words for the history.
    #[serde(default)]
    note: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct ExitArgs {
    employee_id: String,
    /// An `employees.exitType` value, e.g. "resignation".
    exit_type: String,
    /// Last working day, YYYY-MM-DD. A day in the past ends the employment now.
    last_working_day: String,
    #[serde(default)]
    resignation_date: Option<String>,
    /// Why they leave, for the record.
    #[serde(default)]
    exit_reason: Option<String>,
    eligible_for_rehire: bool,
    /// Needed when people report to the leaver: the employee id of their next manager.
    #[serde(default)]
    hand_over_to: Option<String>,
    /// true: ask Admin to remove their account on the last working day.
    #[serde(default)]
    remove_access: bool,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct RehireArgs {
    employee_id: String,
    /// The new joining day, after the last working day. YYYY-MM-DD.
    join_date: String,
    /// What is omitted stays as it was in the old job; an empty text clears a department, location or manager.
    #[serde(default)]
    job_title: Option<String>,
    #[serde(default)]
    department: Option<String>,
    #[serde(default)]
    location: Option<String>,
    #[serde(default)]
    manager_id: Option<String>,
    #[serde(default)]
    employment_type: Option<String>,
    /// Omit for no probation.
    #[serde(default)]
    probation_end_date: Option<String>,
    #[serde(default)]
    notice_period_days: Option<f64>,
    /// true: ask Admin to give their access back.
    #[serde(default)]
    restore_access: bool,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct BalanceArgs {
    /// The leave year, e.g. 2026. Omit for the current one.
    #[serde(default)]
    year: Option<i64>,
    /// Only this employee.
    #[serde(default)]
    employee_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct DecideArgs {
    /// The request's id (a `leave` record).
    leave_id: String,
    /// true approves, false declines.
    approve: bool,
    /// What the employee is told; needed when declining.
    #[serde(default)]
    note: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct CancelLeaveArgs {
    /// The request's id (a `leave` record).
    leave_id: String,
    /// What the employee is told.
    note: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct AdjustArgs {
    employee_id: String,
    /// The code of a paid leave type, e.g. "casual".
    leave_type: String,
    /// The leave year, e.g. 2026.
    leave_year: i32,
    /// Days to add, or to take away with a minus; in half days.
    days: f64,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct MonthArgs {
    /// YYYY-MM, at most one month ahead.
    month: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct PrepareArgs {
    /// YYYY-MM, at most one month ahead.
    month: String,
    /// Only these people (ids from get_payroll_plan that are ready); everyone who is ready without it.
    #[serde(default)]
    employee_ids: Option<Vec<String>>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct RunArgs {
    /// The run's id (a `payroll-runs` record).
    run_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct LineArgs {
    /// The salary line's id (from get_payroll_run).
    line_id: String,
}

pub fn tools(sealer: &Sealer) -> Vec<McpTool> {
    let mut all = reads();
    all.extend(org_chart());
    all.extend(people(sealer));
    all.extend(leave());
    all.extend(payroll());
    all.extend(care::tools());
    all.extend(company::tools());
    all.extend(pay::tools());
    all.extend(reach::tools());
    all
}

fn reads() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_hr_overview",
            "The HR desk at a glance: head counts, who joined and left this month, people by department, what waits for a decision, who joins, leaves or ends probation soon, holidays, the latest payroll run and the months to prepare, and members with the Employee portal but no employee record.",
            |call: ToolCall, _a: NoArgs| async move {
                let mut out = desk_overview(&call.state, &call.org, &call.actor).await?;
                if let Some(run) = out["payroll"].as_object_mut() {
                    run.remove("net");
                }
                // Dates of birth stay on the desk's page.
                if let Some(o) = out.as_object_mut() {
                    o.remove("birthdays");
                }
                Ok(out)
            },
        ),
        McpTool::read(
            "get_employee_profile",
            "One employee's job, manager, direct reports, seats on the org chart, leave balances, leave requests and history. Says whether pay and a salary account are on record; never the amounts or the account.",
            |call: ToolCall, a: EmployeeArgs| async move {
                let p = read_profile(&call.state, &call.org, &call.actor, &a.employee_id).await?;
                Ok(json!({
                    "employee": person(&p["employee"]), "work": company::work_of(&p["details"]), "manager": p["manager"], "reports": p["reports"], "seats": p["seats"],
                    "hasPay": !p["current"].is_null(), "balances": p["balances"],
                    "leave": only_each(&p["leave"], &LEAVE), "history": only_each(&p["history"], &HISTORY),
                }))
            },
        ),
        McpTool::read(
            "list_leave_balances",
            "Leave balances per employee and leave type for a leave year: granted, carried over, adjusted, taken, waiting and available.",
            |call: ToolCall, a: BalanceArgs| async move {
                let q = YearQuery { year: a.year };
                let mut out = balances_of_year(&call.state, &call.org, &call.actor, &q).await?;
                if let (Some(id), Some(rows)) = (a.employee_id, out["rows"].as_array_mut()) {
                    rows.retain(|r| r["employee"]["id"] == id);
                    if rows.is_empty() {
                        return Err(ApiError::not_found("No such employee."));
                    }
                }
                Ok(out)
            },
        ),
        McpTool::read(
            "list_payroll_runs",
            "The monthly payroll runs, newest first, with their status, people, holds and blocking issues, and the months it is time to prepare. No amounts.",
            |call: ToolCall, _a: NoArgs| async move {
                let out = list_runs(&call.state, &call.org, &call.actor).await?;
                Ok(json!({ "runs": only_each(&out["runs"], &RUN), "dueMonths": out["dueMonths"] }))
            },
        ),
        McpTool::read(
            "get_payroll_run",
            "One payroll run with a line per person: days paid and unpaid, issues and holds, and whose salary changed since the draft was worked out. No amounts.",
            |call: ToolCall, a: RunArgs| async move {
                read_run(&call.state, &call.org, &call.actor, &a.run_id)
                    .await
                    .map(|out| run_answer(&out))
            },
        ),
    ]
}

fn org_chart() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "find_employees",
            "Finds employees by name, code, email, job title or department, 50 a page, with their manager. No pay, bank or home details.",
            |call: ToolCall, a: FindArgs| async move {
                let q = DirectoryQuery {
                    q: a.search.unwrap_or_default(),
                    status: a.status.unwrap_or_default(),
                    department: a.department.unwrap_or_default(),
                    team: a.team.unwrap_or_default(),
                    employment_type: a.employment_type.unwrap_or_default(),
                    manager: a.manager_id.unwrap_or_default(),
                    sort: a.sort.unwrap_or_default(),
                    dir: if a.descending { "desc" } else { "asc" }.into(),
                    page: a.page,
                };
                directory::find(&call.state.records, &call.org, &q).await
            },
        ),
        McpTool::read(
            "get_hr_analytics",
            "Head count, joiners, leavers, attrition, leave and bank-change requests, approval rate and decision time over 30, 90, 180 or 365 days against the same number of days before, with departments, employment types, tenure and the last twelve months. No amounts.",
            |call: ToolCall, a: AnalyticsArgs| async move {
                analytics::read(&call.state.records, &call.org, &call.actor, a.days).await
            },
        ),
        McpTool::read(
            "list_team_structures",
            "The teams of the org chart with how many seats each has: filled, open, optional and by employment type. No costs. The seats themselves are the team-seats records.",
            |call: ToolCall, _a: NoArgs| async move {
                let mut out = list_teams(&call.state.records, &call.org).await?;
                for team in out["teams"].as_array_mut().into_iter().flatten() {
                    for key in ["filledCost", "openCost"] {
                        team.as_object_mut().map(|t| t.remove(key));
                    }
                    for row in team["byEmployment"].as_array_mut().into_iter().flatten() {
                        row.as_object_mut().map(|r| r.remove("monthlyCost"));
                    }
                }
                Ok(out)
            },
        ),
        McpTool::read(
            "list_team_shares",
            "The public links to a team's org chart: who they are for, whether they show pay and scorecards, until when they work. The address itself is only told when a link is made.",
            |call: ToolCall, a: TeamArgs| async move {
                shares::list_of(&call.state.records, &call.org, &a.team_id).await
            },
        ),
        McpTool::write(
            "share_team_structure",
            "Makes a public link to a team's org chart: anyone with it sees the seats and who sits in them, without sign-in. The answer holds the address, which is shown only once. A link that shows pay is made on the org chart page.",
            |call: ToolCall, a: ShareArgs| async move {
                let input = shares::ShareInput {
                    label: a.label.unwrap_or_default(),
                    pay: false,
                    scorecard: a.scorecard,
                    expires_in_days: a.expires_in_days,
                };
                let st = &call.state.records;
                shares::make(st, &call.org, &call.actor, &a.team_id, &input).await
            },
        )
        .confirmed(),
        McpTool::write(
            "stop_team_share",
            "Stops a public link to a team's org chart. The link cannot be opened again.",
            |call: ToolCall, a: ShareIdArgs| async move {
                shares::stop(&call.state.records, &call.org, &a.share_id).await
            },
        )
        .confirmed(),
        McpTool::write(
            "remove_team_seat",
            "Removes a seat from the org chart. The seats under it move up to where it sat, or go with it (with_team).",
            |call: ToolCall, a: SeatArgs| async move {
                let st = &call.state.records;
                take_seat(st, &call.org, &call.actor, &a.seat_id, a.with_team).await
            },
        )
        .confirmed(),
        McpTool::write(
            "remove_team_structure",
            "Removes a team structure with every seat in it.",
            |call: ToolCall, a: TeamArgs| async move {
                take_team(&call.state.records, &call.org, &call.actor, &a.team_id).await
            },
        )
        .confirmed(),
    ]
}

fn people(sealer: &Sealer) -> Vec<McpTool> {
    let sealer = sealer.clone();
    vec![
        McpTool::write(
            "hire_employee",
            "Adds an employee with their job. Pay, bank account and personal details are added on their profile in the HR portal.",
            move |call: ToolCall, a: HireArgs| {
                let sealer = sealer.clone();
                async move {
                    let input = HireInput {
                        name: a.name,
                        email: a.email,
                        job_title: a.job_title,
                        employment_type: a.employment_type,
                        join_date: a.join_date,
                        employee_code: a.employee_code,
                        department: a.department,
                        location: a.location,
                        manager_id: a.manager_id,
                        probation_end_date: a.probation_end_date,
                        notice_period_days: a.notice_period_days,
                        candidate_id: a.candidate_id,
                        account: (!a.portals.is_empty()).then(|| AccountInput {
                            role: "member".into(),
                            portals: a.portals,
                        }),
                        ..HireInput::default()
                    };
                    hire_person(&call.state, &sealer, &call.org, &call.actor, &input)
                        .await
                        .map(|out| person_answer(&out))
                }
            },
        ),
        McpTool::write(
            "change_employee_job",
            "Changes an employee's title, department, location, manager, employment type, probation end or notice period, with a history entry. What is omitted stays.",
            |call: ToolCall, a: JobArgs| async move {
                let now = crate::store::employee(&call.state.records, &call.org, &a.employee_id)
                    .await?
                    .values;
                let keep = |given: Option<String>, key: &str| {
                    given.or_else(|| crate::store::opt(&now, key).map(str::to_owned))
                };
                let input = JobInput {
                    job_title: keep(a.job_title, "jobTitle").unwrap_or_default(),
                    department: keep(a.department, "department"),
                    location: keep(a.location, "location"),
                    manager_id: keep(a.manager_id, "manager"),
                    employment_type: keep(a.employment_type, "employmentType").unwrap_or_default(),
                    probation_end_date: keep(a.probation_end_date, "probationEndDate"),
                    notice_period_days: a.notice_period_days,
                    effective_date: a.effective_date,
                    reason: a.change_reason,
                    note: a.note,
                };
                change_job(&call.state, &call.org, &call.actor, &a.employee_id, &input)
                    .await
                    .map(|out| person_answer(&out))
            },
        ),
        McpTool::write(
            "record_employee_exit",
            "Records that someone leaves: they serve notice until the last working day, or leave at once when it has passed. Their direct reports need a new manager (hand_over_to).",
            |call: ToolCall, a: ExitArgs| async move {
                let input = ExitInput {
                    exit_type: a.exit_type,
                    resignation_date: a.resignation_date,
                    exit_date: a.last_working_day,
                    reason: a.exit_reason,
                    eligible_for_rehire: a.eligible_for_rehire,
                    hand_over_to: a.hand_over_to,
                    remove_access: a.remove_access,
                };
                record_exit(&call.state, &call.org, &call.actor, &a.employee_id, &input)
                    .await
                    .map(|out| person_answer(&out))
            },
        )
        .confirmed(),
        McpTool::write(
            "cancel_employee_exit",
            "Keeps someone who is serving notice: the exit is cleared. The reason goes into their history.",
            |call: ToolCall, a: EmployeeArgs| async move {
                let why = said(call.reason.clone());
                undo_exit(&call.state, &call.org, &call.actor, &a.employee_id, &why)
                    .await
                    .map(|out| person_answer(&out))
            },
        ),
        McpTool::write(
            "rehire_employee",
            "Takes back someone who has left, on their old record. The reason goes into their history.",
            |call: ToolCall, a: RehireArgs| async move {
                let input = RehireInput {
                    join_date: a.join_date,
                    job_title: a.job_title,
                    department: a.department,
                    location: a.location,
                    manager_id: a.manager_id,
                    employment_type: a.employment_type,
                    probation_end_date: a.probation_end_date,
                    notice_period_days: a.notice_period_days,
                    reason: call.reason.clone().unwrap_or_default(),
                    restore_access: a.restore_access,
                };
                rehire_person(&call.state, &call.org, &call.actor, &a.employee_id, &input)
                    .await
                    .map(|out| person_answer(&out))
            },
        )
        .confirmed(),
    ]
}

fn leave() -> Vec<McpTool> {
    let request = |out: Value| json!({ "leave": only(&out["leave"], &LEAVE) });
    vec![
        McpTool::write(
            "decide_leave_request",
            "Approves or declines a waiting leave request. Approval is refused when the balance no longer covers it, or when it is unpaid leave in a month whose payroll is approved.",
            move |call: ToolCall, a: DecideArgs| async move {
                let d = Decision {
                    approve: a.approve,
                    note: a.note,
                };
                decide_leave(&call.state, &call.org, &call.actor, &a.leave_id, &d)
                    .await
                    .map(request)
            },
        )
        .confirmed(),
        McpTool::write(
            "cancel_leave_request",
            "Takes back a waiting or approved leave request; the days return to the balance and the employee sees the note.",
            move |call: ToolCall, a: CancelLeaveArgs| async move {
                let why = said(Some(a.note));
                cancel_leave(&call.state, &call.org, &call.actor, &a.leave_id, &why)
                    .await
                    .map(request)
            },
        )
        .confirmed(),
        McpTool::write(
            "adjust_leave_balance",
            "Adds days to, or takes days from, an employee's balance of a paid leave type. The reason is kept with the adjustment.",
            |call: ToolCall, a: AdjustArgs| async move {
                let input = LeaveAdjustInput {
                    employee_id: a.employee_id,
                    leave_type: a.leave_type,
                    leave_year: Some(f64::from(a.leave_year)),
                    days: Some(a.days),
                    note: call.reason.clone(),
                };
                let out = adjust_balance(&call.state, &call.org, &call.actor, &input).await?;
                Ok(json!({ "balances": out["balances"] }))
            },
        )
        .confirmed(),
    ]
}

fn payroll() -> Vec<McpTool> {
    vec![
        McpTool::write(
            "prepare_payroll_run",
            "Drafts a month's payroll run and works out the salaries of everyone who can be paid, or of the people you choose. Nobody is paid twice for a month.",
            |call: ToolCall, a: PrepareArgs| async move {
                let month = MonthBody { month: a.month, employees: a.employee_ids };
                prepare_month(&call.state.records, &call.org, &call.actor, &month, None)
                    .await
                    .map(|out| run_answer(&out))
            },
        ),
        McpTool::write(
            "recompute_payroll_run",
            "Works a draft run out again after pay, leave, targets or bank details changed. Adjustments and holds stay.",
            |call: ToolCall, a: RunArgs| async move {
                recompute_run(&call.state, &call.org, &call.actor, &a.run_id)
                    .await
                    .map(|out| run_answer(&out))
            },
        ),
        McpTool::write(
            "approve_payroll_run",
            "Approves a draft run and tells Finance. Refused while a salary that is not on hold has a blocking issue, or when something changed since the run was worked out.",
            |call: ToolCall, a: RunArgs| async move {
                approve_run(&call.state, &call.org, &call.actor, &a.run_id)
                    .await
                    .map(|out| run_answer(&out))
            },
        )
        .confirmed(),
        McpTool::write(
            "return_payroll_run",
            "Sends an approved run back to draft; the reason is shown on the run.",
            |call: ToolCall, a: RunArgs| async move {
                let why = said(call.reason.clone());
                return_run(&call.state, &call.org, &call.actor, &a.run_id, &why)
                    .await
                    .map(|out| run_answer(&out))
            },
        )
        .confirmed(),
        McpTool::write(
            "release_payroll_run",
            "Releases an approved run: the payable salaries become payslips on the Employee portal. Cannot be undone.",
            |call: ToolCall, a: RunArgs| async move {
                release_run(&call.state, &call.org, &call.actor, &a.run_id)
                    .await
                    .map(|out| run_answer(&out))
            },
        )
        .confirmed(),
        McpTool::write(
            "delete_payroll_draft",
            "Deletes a draft run with its adjustments and holds. The month can be prepared again.",
            |call: ToolCall, a: RunArgs| async move {
                drop_run(&call.state, &call.org, &call.actor, &a.run_id).await?;
                Ok(json!({ "deleted": true }))
            },
        )
        .confirmed(),
        McpTool::write(
            "hold_salary",
            "Puts one salary of a draft run on hold, so it is not paid; the reason is shown on the line.",
            |call: ToolCall, a: LineArgs| async move {
                let why = said(call.reason.clone());
                hold_line(&call.state, &call.org, &call.actor, &a.line_id, &why)
                    .await
                    .map(|out| run_answer(&out))
            },
        )
        .confirmed(),
        McpTool::write(
            "release_salary_hold",
            "Takes one salary of a draft run off hold, so it is paid with the run.",
            |call: ToolCall, a: LineArgs| async move {
                unhold_line(&call.state, &call.org, &call.actor, &a.line_id)
                    .await
                    .map(|out| run_answer(&out))
            },
        )
        .confirmed(),
    ]
}
