//! MCP tools for goals, reviews, trainings, records, attendance, checklists, announcements, requests and a manager's
//! team (see `mcp.rs`). What a review says (the assessments) is private and stays on the portal's pages.

use super::{IdArgs, MonthArgs, NoArgs, all, me, shown, strip};
use crate::rules::TeamDecision;
use crate::store::{self, Me};
use crate::{attendance, checklists, expenses, growth, news, notices, people, requests, team};
use portal_engine::error::ApiResult;
use portal_engine::mcp::{McpTool, ToolCall, schemars};
use serde::Deserialize;
use serde_json::{Value, json};

args!(GoalArgs {
    /// The goal's id, from list_my_goals.
    id: String,
    /// How far you are, 0 to 100.
    progress: f64,
    #[serde(default)]
    note: Option<String>,
    /// The goal is reached: it is closed.
    #[serde(default)]
    done: bool,
});
args!(TrainingArgs {
    /// The training's id, from list_my_goals.
    id: String,
    /// in-progress or completed.
    status: String,
    /// A link to the certificate.
    #[serde(default)]
    certificate: Option<String>,
    #[serde(default)]
    note: Option<String>,
});
args!(AssessArgs {
    /// The review's id, from list_my_goals.
    id: String,
    /// Your own assessment, at least 10 characters.
    assessment: String,
});
args!(MarkArgs {
    /// A value of the attendance-marks list (describe_portal), such as present.
    status: String,
    #[serde(default)]
    note: Option<String>,
});
args!(StepArgs {
    /// The checklist's id, from list_my_checklists.
    checklist_id: String,
    /// The step's key, such as s1.
    step: String,
    /// true: done; false: not done after all.
    done: bool,
    #[serde(default)]
    note: Option<String>,
});
args!(LinkArgs {
    /// What it is, such as Portfolio.
    label: String,
    /// https://…
    url: String,
});
args!(AboutArgs {
    /// A few words about you; "" takes them away. Left out, they stay.
    #[serde(default)]
    bio: Option<String>,
    /// All of your links; the ones you leave out go. Without it they stay.
    #[serde(default)]
    links: Option<Vec<LinkArgs>>,
});
args!(WayArgs {
    /// A kind from get_my_notice_settings.
    kind: String,
    /// It rings the bell of the portal.
    bell: bool,
    /// It comes by email too, when that kind can.
    email: bool,
});
args!(AskArgs {
    /// What you need, in a few words.
    title: String,
    /// A value of the request-types list (describe_portal).
    kind: String,
    /// low, medium or high; medium when left out.
    #[serde(default)]
    priority: Option<String>,
    /// The day it is needed, YYYY-MM-DD.
    #[serde(default)]
    needed_by: Option<String>,
    #[serde(default)]
    details: Option<String>,
});
args!(DecideRequestArgs {
    /// The request's id, from get_my_team.
    id: String,
    /// approved or declined.
    decision: String,
    /// Needed when declining.
    #[serde(default)]
    note: Option<String>,
});
args!(ReviewArgs {
    /// The review's id, from get_my_team.
    id: String,
    /// exceeds, meets, partly-meets or below.
    rating: String,
    /// 0 to 10.
    #[serde(default)]
    score: Option<f64>,
    /// Your assessment, at least 10 characters.
    assessment: String,
    #[serde(default)]
    action_plan: Option<String>,
});
args!(GoalNoteArgs {
    /// The goal's id, from get_my_team.
    id: String,
    note: String,
});
args!(HandOverArgs {
    /// The work email of the colleague who answers for you.
    to_email: String,
    /// YYYY-MM-DD.
    start_date: String,
    /// YYYY-MM-DD, the last day.
    end_date: String,
    #[serde(default)]
    note: Option<String>,
});

pub fn tools() -> Vec<McpTool> {
    let mut all = own();
    all.extend(around());
    all.extend(days());
    all.extend(managers());
    all
}

fn own() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_my_goals",
            "Your goals with their progress, your reviews (without what they say) and your trainings.",
            |c: ToolCall, _: NoArgs| async move {
                let me = me(&c)?;
                Ok(json!({
                    "goals": all(&me, "goals", &me.mine("goals").await?),
                    "reviews": all(&me, "reviews", &me.mine("reviews").await?),
                    "trainings": all(&me, "trainings", &me.mine("trainings").await?),
                }))
            },
        ),
        McpTool::write(
            "report_my_goal",
            "Tells HR and your manager how far you are with a goal, or that it is reached.",
            |c: ToolCall, a: GoalArgs| async move {
                let me = me(&c)?;
                let input = growth::GoalInput {
                    progress: Some(a.progress),
                    note: a.note,
                    done: a.done,
                };
                let g = growth::report_goal(&me, &a.id, &input).await?;
                Ok(shown(&me, "goals", &g))
            },
        ),
        McpTool::write(
            "report_my_training",
            "Says that you started or finished a training.",
            |c: ToolCall, a: TrainingArgs| async move {
                let me = me(&c)?;
                let input = growth::TrainingInput {
                    status: Some(a.status),
                    certificate: a.certificate,
                    note: a.note,
                };
                let t = growth::report_training(&me, &a.id, &input).await?;
                Ok(shown(&me, "trainings", &t))
            },
        ),
        McpTool::write(
            "send_my_self_assessment",
            "Sends your own part of a review to your manager. You can send it again until they write theirs.",
            |c: ToolCall, a: AssessArgs| async move {
                let me = me(&c)?;
                let input = growth::SelfInput {
                    assessment: Some(a.assessment),
                };
                let r = growth::self_assess(&me, &a.id, &input).await?;
                Ok(shown(&me, "reviews", &r))
            },
        ),
        McpTool::read(
            "list_my_records",
            "Your documents, benefits and equipment, without their numbers. Files open on the portal's page.",
            |c: ToolCall, _: NoArgs| async move {
                let me = me(&c)?;
                let items = me.mine("documents").await?;
                Ok(json!({ "records": all(&me, "documents", &items) }))
            },
        ),
        McpTool::read(
            "list_announcements",
            "The announcements of the organization that are out and meant for you.",
            |c: ToolCall, _: NoArgs| async move { news::page(&me(&c)?).await },
        ),
    ]
}

/// Who works here, what you show of yourself, and which notices reach you.
fn around() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_colleagues",
            "Everyone who works here: name, work email, job, department, team, manager, place, and the bio and links they show.",
            |c: ToolCall, _: NoArgs| async move { people::directory(&me(&c)?).await },
        ),
        McpTool::read(
            "get_my_work_arrangement",
            "How you work as HR has it: position, team, shift, hours a day, work days, place, and the bio and links you show.",
            |c: ToolCall, _: NoArgs| async move { people::own(&me(&c)?).await },
        ),
        McpTool::write(
            "change_my_bio",
            "Changes the bio and links your colleagues see. A photo is changed on the portal's page.",
            |c: ToolCall, a: AboutArgs| async move {
                let links = a.links.map(|all| {
                    let one = |l: LinkArgs| people::Shown {
                        label: l.label,
                        url: l.url,
                    };
                    all.into_iter().map(one).collect()
                });
                let input = people::AboutInput {
                    bio: a.bio,
                    links,
                    photo: None,
                };
                people::save_about(&me(&c)?, &input).await
            },
        ),
        McpTool::read(
            "get_my_notice_settings",
            "Which kinds of notices reach you, and whether by the bell, by email or both.",
            |c: ToolCall, _: NoArgs| async move { notices::choices(&me(&c)?).await },
        ),
        McpTool::write(
            "change_my_notice_settings",
            "Chooses how one kind of notice reaches you. Notices about your bank account always come.",
            |c: ToolCall, a: WayArgs| async move {
                let way = notices::Way {
                    bell: a.bell,
                    email: a.email,
                };
                let input = notices::ChoicesInput {
                    ways: [(a.kind, way)].into(),
                };
                notices::choose(&me(&c)?, &input).await
            },
        ),
    ]
}

async fn ask(me: &Me<'_>, a: AskArgs) -> ApiResult<Value> {
    let values = store::set([
        ("title", json!(a.title)),
        ("type", json!(a.kind)),
        ("priority", json!(a.priority.as_deref().unwrap_or("medium"))),
        ("neededBy", json!(a.needed_by)),
        ("details", json!(a.details)),
    ]);
    let made = requests::file(me, values).await?;
    Ok(shown(me, "requests", &made))
}

fn days() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_my_attendance",
            "A month of your attendance: the marks, your leave, holidays and weekly days off.",
            |c: ToolCall, a: MonthArgs| async move { attendance::month(&me(&c)?, a.month).await },
        ),
        McpTool::write(
            "mark_my_attendance",
            "Marks today for you. A day that HR marked cannot be changed.",
            |c: ToolCall, a: MarkArgs| async move {
                let me = me(&c)?;
                let input = attendance::MarkInput {
                    status: Some(a.status),
                    note: a.note,
                };
                let m = attendance::mark(&me, &input).await?;
                Ok(shown(&me, "attendance", &m))
            },
        ),
        McpTool::read(
            "list_my_checklists",
            "Your joining and leaving checklists, the steps you owe as a manager, and the equipment you still have.",
            |c: ToolCall, _: NoArgs| async move { checklists::page(&me(&c)?).await },
        ),
        McpTool::write(
            "tick_my_step",
            "Marks your own step of a checklist (or your step as a manager) as done or not done.",
            |c: ToolCall, a: StepArgs| async move {
                let me = me(&c)?;
                let input = checklists::TickInput {
                    done: a.done,
                    note: a.note,
                };
                checklists::tick(&me, &a.checklist_id, &a.step, &input).await?;
                checklists::page(&me).await
            },
        ),
        McpTool::read(
            "list_my_requests",
            "What you asked for (equipment, access, letters) with the answers.",
            |c: ToolCall, _: NoArgs| async move {
                let me = me(&c)?;
                let items = me.mine("requests").await?;
                Ok(json!({ "requests": all(&me, "requests", &items) }))
            },
        ),
        McpTool::write(
            "send_request",
            "Asks the team for something: equipment, access, a letter, a remote day. Your manager and the desk are told.",
            |c: ToolCall, a: AskArgs| async move { ask(&me(&c)?, a).await },
        ),
        McpTool::write(
            "withdraw_my_request",
            "Takes back a request that is not closed yet.",
            |c: ToolCall, a: IdArgs| async move {
                let me = me(&c)?;
                let r = requests::withdraw(&me, &a.id).await?;
                Ok(shown(&me, "requests", &r))
            },
        )
        .confirmed(),
    ]
}

/// The team without the private values of its records.
pub fn strip_all(me: &Me<'_>, module: &str, list: &mut Value) {
    for r in list.as_array_mut().into_iter().flatten() {
        strip(me, module, r);
    }
}

fn managers() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "get_my_team",
            "For managers: your people with today's attendance and leave, their goals, trainings and reviews, and what \
             waits for your answer (leave, requests, expense claims, reviews, checklist steps).",
            |c: ToolCall, _: NoArgs| async move {
                let me = me(&c)?;
                let mut t = team::overview(&me).await?;
                for module in ["goals", "trainings", "reviews"] {
                    strip_all(&me, module, &mut t[module]);
                }
                for (key, module) in [
                    ("leave", "leave-requests"),
                    ("requests", "requests"),
                    ("expenses", "expense-claims"),
                    ("reviews", "reviews"),
                ] {
                    strip_all(&me, module, &mut t["waiting"][key]);
                }
                Ok(t)
            },
        ),
        McpTool::write(
            "decide_team_request",
            "For managers: approves or declines a request of someone you answer for. The desk closes it.",
            |c: ToolCall, a: DecideRequestArgs| async move {
                let me = me(&c)?;
                let input = TeamDecision {
                    decision: Some(a.decision),
                    note: a.note,
                };
                let r = requests::decide(&me, &a.id, &input).await?;
                Ok(shown(&me, "requests", &r))
            },
        )
        .confirmed(),
        McpTool::write(
            "decide_team_expense",
            "For managers: approves or declines an expense claim of someone you answer for. Finance has the last word.",
            |c: ToolCall, a: DecideRequestArgs| async move {
                let me = me(&c)?;
                let input = TeamDecision {
                    decision: Some(a.decision),
                    note: a.note,
                };
                let r = expenses::decide(&me, &a.id, &input).await?;
                Ok(shown(&me, "expense-claims", &r))
            },
        )
        .confirmed(),
        McpTool::write(
            "finish_team_review",
            "For managers: writes your part of a report's review and finishes it. The person then reads it.",
            |c: ToolCall, a: ReviewArgs| async move {
                let me = me(&c)?;
                let input = growth::ManagerInput {
                    rating: Some(a.rating),
                    score: a.score,
                    assessment: Some(a.assessment),
                    action_plan: a.action_plan,
                };
                let r = growth::manager_assess(&me, &a.id, &input).await?;
                Ok(shown(&me, "reviews", &r))
            },
        )
        .confirmed(),
        McpTool::write(
            "note_team_goal",
            "For managers: writes a note on a goal of someone who reports to you.",
            |c: ToolCall, a: GoalNoteArgs| async move {
                let me = me(&c)?;
                let input = growth::NoteInput { note: Some(a.note) };
                let g = growth::note_goal(&me, &a.id, &input).await?;
                Ok(shown(&me, "goals", &g))
            },
        ),
        McpTool::read(
            "list_my_hand_overs",
            "For managers: to whom you hand over leave and request approvals while away, and for whom you stand in.",
            |c: ToolCall, _: NoArgs| async move { team::hand_overs(&me(&c)?).await },
        ),
        McpTool::write(
            "hand_over_approvals",
            "For managers: a colleague answers leave and requests of your people from one day to another.",
            |c: ToolCall, a: HandOverArgs| async move {
                let me = me(&c)?;
                let input = team::HandOver {
                    to_email: Some(a.to_email),
                    start_date: Some(a.start_date),
                    end_date: Some(a.end_date),
                    note: a.note,
                };
                let d = team::hand_over(&me, &input).await?;
                Ok(shown(&me, "delegations", &d))
            },
        )
        .confirmed(),
        McpTool::write(
            "end_hand_over",
            "For managers: takes your approvals back before the last day.",
            |c: ToolCall, a: IdArgs| async move {
                let me = me(&c)?;
                let d = team::take_back(&me, &a.id).await?;
                Ok(shown(&me, "delegations", &d))
            },
        ),
    ]
}
