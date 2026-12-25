//! MCP tools of the Employee portal: a person's own work through their AI app, with the same functions and rules as the
//! pages. They act for the signed-in person only, so the operator's token cannot use them. No answer carries a salary,
//! a bank account, a phone or an address: those stay on the portal's pages.

use crate::routes::person;
use crate::rules::{Achievement, GoalResult, LeaveInput, TargetInput, TeamDecision};
use crate::store::{self, Me};
use crate::{bank, expenses, home, leave, notices, targets};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use portal_engine::records::RecordView;
use serde::Deserialize;
use serde_json::{Value, json};

macro_rules! args {
    ($name:ident { $($(#[$field_doc:meta])* $field:ident: $kind:ty,)* }) => {
        #[derive(Deserialize, schemars::JsonSchema)]
        #[schemars(crate = "portal_engine::mcp::schemars")]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct $name { $($(#[$field_doc])* $field: $kind,)* }
    };
}

#[path = "mcp_desk.rs"]
mod desk;
#[path = "mcp_meetings.rs"]
mod meet;
#[path = "mcp_people.rs"]
mod people;

args!(NoArgs {});
args!(IdArgs {
    /// The record's id, from the list tool.
    id: String,
});
args!(ReadArgs {
    /// The notice's id; leave it out to mark every notice as read.
    #[serde(default)]
    id: Option<String>,
});
args!(MonthArgs {
    /// YYYY-MM; this month when left out.
    #[serde(default)]
    month: Option<String>,
});
args!(LeaveArgs {
    /// Why, in a few words.
    #[serde(default)]
    summary: Option<String>,
    /// A leave type's code from list_my_leave.
    leave_type: String,
    /// YYYY-MM-DD.
    start_date: String,
    /// YYYY-MM-DD, the last day off; the first day when left out.
    #[serde(default)]
    end_date: Option<String>,
    /// first-half or second-half, for a single day.
    #[serde(default)]
    half_day: Option<String>,
    /// Who covers the work.
    #[serde(default)]
    handover: Option<String>,
});
args!(DecideArgs {
    /// The request's id, from list_team_leave.
    id: String,
    /// approved or declined.
    decision: String,
    /// Needed when declining.
    #[serde(default)]
    note: Option<String>,
});
args!(AchievementArgs {
    title: String,
    #[serde(default)]
    details: String,
});
args!(GoalArgs {
    /// The goal's name, as it stands in the target's `goals` before the colon.
    goal: String,
    achieved: f64,
});
args!(ReportArgs {
    /// The target's id, from list_my_targets.
    id: String,
    /// How much of it is done, 0 to 100.
    percent: f64,
    /// The number reached, when the target has one.
    #[serde(default)]
    achieved_value: Option<f64>,
    /// What was achieved, in words.
    comment: String,
    #[serde(default)]
    achievements: Vec<AchievementArgs>,
    /// The number reached for each of the target's goals, when it has them.
    #[serde(default)]
    goals: Vec<GoalArgs>,
});
args!(ClaimArgs {
    /// What the money was spent on.
    description: String,
    amount: f64,
    /// A value of the expense-categories list (describe_portal).
    category: String,
    /// The day it was spent, YYYY-MM-DD.
    date: String,
    /// Who was paid.
    #[serde(default)]
    merchant: Option<String>,
    /// A value of the claim-payment-methods list.
    #[serde(default)]
    payment_method: Option<String>,
    #[serde(default)]
    bill_number: Option<String>,
    #[serde(default)]
    notes: Option<String>,
});

/// Who the tool acts for; the operator is nobody's employee.
fn me(c: &ToolCall) -> ApiResult<Me<'_>> {
    let person = c.person.as_ref().ok_or_else(|| {
        ApiError::forbidden("This tool acts for the signed-in employee. Connect as a person.")
    })?;
    Ok(Me {
        records: &c.state.records,
        org: &c.org,
        email: &person.user.email,
    })
}

/// A record without its private values.
fn shown(me: &Me<'_>, module: &str, r: &RecordView) -> Value {
    json!({ "id": r.id, "version": r.version, "values": me.records.shareable(module, &r.values) })
}

fn all(me: &Me<'_>, module: &str, records: &[RecordView]) -> Vec<Value> {
    records.iter().map(|r| shown(me, module, r)).collect()
}

/// Takes the private values out of a record that is already JSON.
fn strip(me: &Me<'_>, module: &str, record: &mut Value) {
    if let Some(v) = record.get_mut("values")
        && let Some(values) = v.as_object()
    {
        *v = Value::Object(me.records.shareable(module, values));
    }
}

fn leave_input(a: LeaveArgs) -> LeaveInput {
    LeaveInput {
        summary: a.summary,
        leave_type: Some(a.leave_type),
        end_date: a.end_date.or_else(|| Some(a.start_date.clone())),
        start_date: Some(a.start_date),
        half_day: a.half_day,
        handover: a.handover,
    }
}

pub fn tools() -> Vec<McpTool> {
    let mut tools = leave_tools();
    tools.extend(work_tools());
    tools.extend(people::tools());
    tools.extend(desk::tools());
    tools.extend(meet::tools());
    tools.into_iter().map(McpTool::for_members).collect()
}

fn leave_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_my_leave",
            "Your leave requests with their status, what is left of each leave type and the types you can ask for.",
            |c: ToolCall, _: NoArgs| async move {
                let me = me(&c)?;
                let about = home::me(&me).await?;
                let requests = me.mine("leave-requests").await?;
                Ok(json!({
                    "balances": about["balances"],
                    "leaveTypes": about["leaveTypes"],
                    "requests": all(&me, "leave-requests", &requests),
                }))
            },
        ),
        McpTool::read(
            "preview_my_leave",
            "What a leave request would cost in days, what is left after it, and why it would be refused, if it would.",
            |c: ToolCall, a: LeaveArgs| async move {
                leave::preview(&me(&c)?, &leave_input(a)).await
            },
        ),
        McpTool::write(
            "apply_for_leave",
            "Asks for leave: the manager and HR are told, and HR decides. Use preview_my_leave first.",
            |c: ToolCall, a: LeaveArgs| async move {
                let me = me(&c)?;
                let made = leave::apply(&me, &leave_input(a)).await?;
                Ok(shown(&me, "leave-requests", &made))
            },
        ),
        McpTool::write(
            "cancel_my_leave",
            "Cancels your own leave that waits for HR, or approved leave that has not started.",
            |c: ToolCall, a: IdArgs| async move {
                let me = me(&c)?;
                let r = leave::cancel(&me, &a.id).await?;
                Ok(shown(&me, "leave-requests", &r))
            },
        )
        .confirmed(),
        McpTool::read(
            "list_team_leave",
            "For managers: the people who report to you and their leave requests.",
            |c: ToolCall, _: NoArgs| async move {
                let me = me(&c)?;
                let (members, leave) = leave::team(&me).await?;
                Ok(json!({
                    "members": members.iter().map(person).collect::<Vec<_>>(),
                    "requests": all(&me, "leave-requests", &leave),
                }))
            },
        ),
        McpTool::write(
            "decide_team_leave",
            "For managers: approves or declines a pending leave request of someone who reports to you. HR has the \
             last word.",
            |c: ToolCall, a: DecideArgs| async move {
                let me = me(&c)?;
                let input = TeamDecision {
                    decision: Some(a.decision),
                    note: a.note,
                };
                let r = leave::decide(&me, &a.id, &input).await?;
                Ok(shown(&me, "leave-requests", &r))
            },
        )
        .confirmed(),
        McpTool::read(
            "get_my_calendar",
            "A month: holidays, weekly days off, your leave and your team's.",
            |c: ToolCall, a: MonthArgs| async move { home::calendar(&me(&c)?, a.month).await },
        ),
    ]
}

fn work_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_my_home",
            "Your day at a glance: your job details, unread notices, this month's targets, leave balances, coming \
             leave, next holiday and claims that wait. Without salary or contact details.",
            |c: ToolCall, _: NoArgs| async move {
                let me = me(&c)?;
                let mut h = home::home(&me).await?;
                strip(&me, "profiles", &mut h["profile"]);
                strip(&me, "payslips", &mut h["payslip"]);
                Ok(h)
            },
        ),
        McpTool::read(
            "list_my_targets",
            "Your monthly targets with their status, your reports and HR's review.",
            |c: ToolCall, _: NoArgs| async move {
                let me = me(&c)?;
                Ok(json!({ "targets": all(&me, "targets", &me.mine("targets").await?) }))
            },
        ),
        McpTool::write(
            "report_my_target",
            "Sends your report on a target to HR. Until HR reviews it, sending it again replaces it.",
            |c: ToolCall, a: ReportArgs| async move {
                let me = me(&c)?;
                let rows = a.achievements.into_iter().map(|r| Achievement {
                    title: r.title,
                    details: r.details,
                });
                let goals = a.goals.into_iter().map(|g| GoalResult {
                    goal: g.goal,
                    achieved: Some(g.achieved),
                });
                let input = TargetInput {
                    goal_results: goals.collect(),
                    achieved_value: a.achieved_value,
                    self_percent: Some(a.percent),
                    self_comment: Some(a.comment),
                    achievements: rows.collect(),
                    version: None,
                };
                let t = targets::submit(&me, &a.id, &input).await?;
                Ok(shown(&me, "targets", &t))
            },
        ),
        McpTool::read(
            "list_my_expense_claims",
            "Your expense claims with their number, status and Finance's note.",
            |c: ToolCall, _: NoArgs| async move {
                let me = me(&c)?;
                let claims = me.mine("expense-claims").await?;
                Ok(json!({ "claims": all(&me, "expense-claims", &claims) }))
            },
        ),
        McpTool::write(
            "file_expense_claim",
            "Sends an expense claim to Finance. The receipt is added on the portal's page afterwards.",
            |c: ToolCall, a: ClaimArgs| async move {
                let me = me(&c)?;
                let values = store::set([
                    ("description", json!(a.description)),
                    ("amount", json!(a.amount)),
                    ("category", json!(a.category)),
                    ("date", json!(a.date)),
                    ("merchant", json!(a.merchant)),
                    ("paymentMethod", json!(a.payment_method)),
                    ("billNumber", json!(a.bill_number)),
                    ("notes", json!(a.notes)),
                ]);
                let claim = expenses::file(&me, values).await?;
                Ok(shown(&me, "expense-claims", &claim))
            },
        ),
        McpTool::write(
            "withdraw_expense_claim",
            "Takes back an expense claim that Finance has not decided yet. It cannot be sent again.",
            |c: ToolCall, a: IdArgs| async move {
                let me = me(&c)?;
                let claim = expenses::withdraw(&me, &a.id).await?;
                Ok(shown(&me, "expense-claims", &claim))
            },
        )
        .confirmed(),
        McpTool::read(
            "list_my_payslips",
            "Which payslips HR has released, with pay dates and days paid. The amounts are only on the portal's page.",
            |c: ToolCall, _: NoArgs| async move {
                let me = me(&c)?;
                Ok(json!({ "payslips": all(&me, "payslips", &me.mine("payslips").await?) }))
            },
        ),
        McpTool::read(
            "list_my_notices",
            "What happened with your leave, salary, claims, bank account and targets, newest first.",
            |c: ToolCall, _: NoArgs| async move {
                let me = me(&c)?;
                let (items, unread) = notices::list(&me).await?;
                Ok(json!({ "unread": unread, "notices": all(&me, "notices", &items) }))
            },
        ),
        McpTool::write(
            "mark_notices_read",
            "Marks one of your notices as read, or all of them.",
            |c: ToolCall, a: ReadArgs| async move {
                let unread = notices::mark_read(&me(&c)?, a.id.as_deref()).await?;
                Ok(json!({ "unread": unread }))
            },
        ),
        McpTool::write(
            "withdraw_bank_change",
            "Takes back your bank account change that HR has not decided yet. Asking for a change needs a proof file, \
             so it is done on the portal's page. The id is on that page too.",
            |c: ToolCall, a: IdArgs| async move {
                let me = me(&c)?;
                let change = bank::withdraw(&me, &a.id).await?;
                Ok(shown(&me, "bank-changes", &change))
            },
        )
        .confirmed(),
    ]
}
