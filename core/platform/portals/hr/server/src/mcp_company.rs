//! MCP tools for how the company is set up, how people work, exits, notices and the payroll plan (see `mcp.rs`). Pay
//! ranges, the exit interview, the settlement and photos stay on the desk's pages.

use super::{MonthArgs, NoArgs};
use crate::announcements::{self, AnnouncementInput};
use crate::details;
use crate::exits::{self, MoveInput, ResignInput};
use crate::notify::{self, NoticeInput};
use crate::routes::directory::lines_of;
use crate::routes::payroll::plan_month;
use crate::setup::{self, SetupInput};
use crate::store::employee;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::mcp::{McpTool, ToolCall};
use serde::Deserialize;
use serde_json::{Map, Value};

const PAY: [&str; 2] = ["minPay", "maxPay"];
const ABOUT: [&str; 4] = ["photo", "bio", "links", "version"];

/// Takes keys out of an object.
fn without(v: &mut Value, keys: &[&str]) {
    if let Some(map) = v.as_object_mut() {
        map.retain(|k, _| !keys.contains(&k.as_str()));
    }
}

fn each(list: &mut Value, change: impl Fn(&mut Value)) {
    list.as_array_mut().into_iter().flatten().for_each(change);
}

/// An exit without what only the desk sees.
fn exit_answer(mut exit: Value) -> Value {
    without(&mut exit, &["interviewNotes", "settlement", "reason"]);
    each(&mut exit["log"], |step| without(step, &["note"]));
    exit
}

/// How someone works, without what they show of themselves.
pub fn work_of(details: &Value) -> Value {
    let mut out = details.clone();
    without(&mut out, &ABOUT);
    out
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct EntryArgs {
    /// department, position, team, grade, shift, location, leave-terms or employment-type.
    list: String,
    /// The entry to change (from get_company_setup); a new one without it.
    #[serde(default)]
    entry_id: Option<String>,
    /// Its name; leave terms and employment types have none.
    #[serde(default)]
    name: String,
    /// What else it holds, by key as get_company_setup answers it. The whole set: a key left out becomes empty.
    #[serde(default)]
    values: Map<String, Value>,
    /// false: it stays with the people who have it, but nobody else can get it.
    #[serde(default)]
    active: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct DropEntryArgs {
    /// The list, as in save_company_setup.
    list: String,
    entry_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct WorkArgs {
    /// The employee's id (an `employees` record).
    employee_id: String,
    /// What changes: position, team, grade, shift (entry ids), workTime (full, part), workFrom (office, remote, hybrid),
    /// workNote, hoursPerDay, workDays (sun to sat), country, region, city. Keys left out stay.
    changes: Map<String, Value>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct StartExitArgs {
    employee_id: String,
    /// The day they told you, YYYY-MM-DD.
    resigned_on: String,
    /// A value of the exitType list (describe_portal), such as resigned.
    exit_type: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct MoveExitArgs {
    /// The exit's id (from list_exits).
    exit_id: String,
    /// approved, notice, clearance, settlement, exited or withdrawn.
    stage: String,
    /// The last working day, YYYY-MM-DD, when the exit is approved.
    #[serde(default)]
    last_day: String,
    #[serde(default)]
    eligible_for_rehire: bool,
    /// The employee who takes over their reports, when the exit is approved.
    #[serde(default)]
    hand_over_to: Option<String>,
    /// true: ask Admin to remove their account on that day.
    #[serde(default)]
    remove_access: bool,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct AnnouncementArgs {
    /// The one to change (from list_staff_announcements); a new one without it. A change sends the whole text again.
    #[serde(default)]
    announcement_id: Option<String>,
    announcement: AnnouncementInput,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct TakeDownArgs {
    /// From list_staff_announcements.
    announcement_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoticeArgs {
    /// general, reminder, event, policy or urgent.
    kind: String,
    title: String,
    #[serde(default)]
    text: String,
    /// A link starting with https://.
    #[serde(default)]
    link: String,
    /// all, department or people.
    audience: String,
    #[serde(default)]
    department: String,
    /// Employee ids, for the audience people.
    #[serde(default)]
    employee_ids: Vec<String>,
}

/// The pay range an entry has stays as it is: a tool neither reads nor changes it.
async fn keep_pay(call: &ToolCall, a: &mut EntryArgs) -> ApiResult<()> {
    if PAY.iter().any(|k| a.values.contains_key(*k)) {
        return Err(ApiError::bad_request(
            "Pay ranges are set on the Company setup page.",
        ));
    }
    let items = setup::all(&call.state.records, &call.org).await?;
    let before = items.iter().find(|i| Some(&i.id) == a.entry_id.as_ref());
    for key in PAY {
        if let Some(amount) = before.and_then(|b| b.values.get(key)) {
            a.values.insert(key.into(), amount.clone());
        }
    }
    Ok(())
}

pub fn tools() -> Vec<McpTool> {
    let mut all = company();
    all.extend(leaving());
    all
}

fn company() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_company_setup",
            "The lists the company is set up with: departments, positions, teams, grades, shifts, work locations, leave terms by country and employment types, each entry with what it holds and how many people have it. Pay ranges are left out.",
            |call: ToolCall, _a: NoArgs| async move {
                let mut out = setup::read_all(&call.state.records, &call.org, &call.actor).await?;
                let lists = out["lists"].as_object_mut().into_iter().flatten();
                for (_, entries) in lists {
                    each(entries, |entry| without(&mut entry["values"], &PAY));
                }
                Ok(out)
            },
        ),
        McpTool::write(
            "save_company_setup",
            "Adds an entry to one of the company's lists or changes one. A renamed department or location follows to the employees who have it.",
            |call: ToolCall, mut a: EntryArgs| async move {
                keep_pay(&call, &mut a).await?;
                let input = SetupInput {
                    name: a.name,
                    active: a.active,
                    values: a.values,
                    version: None,
                };
                let at = (a.list.as_str(), a.entry_id.as_deref());
                let st = &call.state.records;
                let mut out = setup::save_item(st, &call.org, &call.actor, at, &input).await?;
                without(&mut out["values"], &PAY);
                Ok(out)
            },
        ),
        McpTool::write(
            "delete_company_setup",
            "Removes an entry from one of the company's lists. Refused while someone has it: switch it off instead.",
            |call: ToolCall, a: DropEntryArgs| async move {
                let at = (a.list.as_str(), a.entry_id.as_str());
                setup::drop_item(&call.state.records, &call.org, &call.actor, at).await
            },
        )
        .confirmed(),
        McpTool::read(
            "get_reporting_lines",
            "Everyone who works here with who they report to, their job, department and team: the organization chart by reporting line. A person without a manager is at the top or still needs one.",
            |call: ToolCall, _a: NoArgs| async move {
                let mut out = lines_of(&call.state.records, &call.org).await?;
                each(&mut out["people"], |p| without(p, &["photo"]));
                Ok(out)
            },
        ),
        McpTool::write(
            "change_work_arrangement",
            "Changes how and where someone works: position, team, grade, shift, full or part time, office, remote or hybrid, hours a day, own work days and the place that decides their holidays. The time tracker and their leave balances follow.",
            |call: ToolCall, mut a: WorkArgs| async move {
                if ABOUT.iter().any(|k| a.changes.contains_key(*k)) {
                    return Err(ApiError::bad_request(
                        "Photo, bio and links are changed on the Employee portal.",
                    ));
                }
                a.changes.retain(|_, v| !v.is_null());
                let st = &call.state.records;
                let emp = employee(st, &call.org, &a.employee_id).await?;
                let d = details::change(st, &call.org, &call.actor, &emp, &a.changes).await?;
                Ok(work_of(&d.view(&setup::all(st, &call.org).await?)))
            },
        ),
        McpTool::write(
            "send_staff_notice",
            "Sends a notice to everyone, to a department or to some people. They see it on the Employee portal. Cannot be taken back.",
            |call: ToolCall, a: NoticeArgs| async move {
                let input = NoticeInput {
                    kind: a.kind,
                    title: a.title,
                    text: a.text,
                    link: a.link,
                    audience: a.audience,
                    department: a.department,
                    employees: a.employee_ids,
                };
                notify::send_notice(&call.state.records, &call.org, &call.actor, &input).await
            },
        )
        .confirmed(),
        McpTool::read(
            "list_staff_notices",
            "The notices HR sent last, with who got them and how many.",
            |call: ToolCall, _a: NoArgs| async move {
                notify::sent(&call.state.records, &call.org).await
            },
        ),
        McpTool::write(
            "save_staff_announcement",
            "Writes or changes an announcement on the Employee portal for everyone, a department or some people. Published, they are told of it on its first day.",
            |call: ToolCall, a: AnnouncementArgs| async move {
                let (st, id) = (&call.state.records, a.announcement_id.as_deref());
                announcements::write(st, &call.org, &call.actor, id, a.announcement).await
            },
        )
        .confirmed(),
        McpTool::write(
            "delete_staff_announcement",
            "Takes an announcement of HR down for good.",
            |call: ToolCall, a: TakeDownArgs| async move {
                let st = &call.state.records;
                announcements::erase(st, &call.org, &call.actor, &a.announcement_id).await
            },
        )
        .confirmed(),
        McpTool::read(
            "list_staff_announcements",
            "The announcements HR wrote, drafts too, with who sees each and until when.",
            |call: ToolCall, _a: NoArgs| async move {
                announcements::all(&call.state.records, &call.org).await
            },
        ),
        McpTool::read(
            "get_payroll_plan",
            "Who a month's payroll can pay before it is drafted: ready, already in a run, not paid in payroll, or without a salary, with what is missing. No amounts.",
            |call: ToolCall, a: MonthArgs| async move {
                let st = &call.state.records;
                let mut out = plan_month(st, &call.org, &call.actor, &a.month).await?;
                without(&mut out, &["gross", "net", "currency"]);
                each(&mut out["people"], |p| without(p, &["gross", "net"]));
                Ok(out)
            },
        ),
    ]
}

fn leaving() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_exits",
            "Everyone who leaves or left: the stage, last working day, what they still have and how far the exit checklist is. The reason, the interview and the settlement are left out.",
            |call: ToolCall, _a: NoArgs| async move {
                let mut out = exits::read_all(&call.state.records, &call.org).await?;
                each(&mut out["exits"], |e| *e = exit_answer(e.take()));
                Ok(out)
            },
        ),
        McpTool::write(
            "start_exit",
            "Notes that someone wants to leave. Nothing changes on their record until the exit is approved with a last working day.",
            |call: ToolCall, a: StartExitArgs| async move {
                let input = ResignInput {
                    employee_id: a.employee_id,
                    resigned_on: a.resigned_on,
                    exit_type: a.exit_type,
                    reason: call.reason.clone(),
                };
                exits::open_exit(&call.state.records, &call.org, &call.actor, &input)
                    .await
                    .map(exit_answer)
            },
        ),
        McpTool::write(
            "move_exit",
            "Moves an exit to its next stage. Approving it records the last working day on the employee record; withdrawing it cancels the exit. The last stage waits until the person has left and returned all equipment.",
            |call: ToolCall, a: MoveExitArgs| async move {
                let input = MoveInput {
                    stage: a.stage,
                    note: call.reason.clone(),
                    exit_date: a.last_day,
                    eligible_for_rehire: a.eligible_for_rehire,
                    hand_over_to: a.hand_over_to,
                    remove_access: a.remove_access,
                };
                exits::move_case(&call.state, &call.org, &call.actor, &a.exit_id, &input)
                    .await
                    .map(exit_answer)
            },
        )
        .confirmed(),
    ]
}
