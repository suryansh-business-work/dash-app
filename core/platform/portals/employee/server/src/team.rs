//! Who a manager answers for, handing that over while away, and the manager's answers. Leave, requests and checklist
//! steps may be handed over to a colleague; goals, reviews and trainings stay between a manager and their own reports.

use crate::notices::{self, Notice};
use crate::routes::person;
use crate::rules::{self, Problems, REASON_MAX, TeamDecision, same_email, text};
use crate::store::{self, Me, clash, refuse, status_is};
use crate::{attendance, checklists, expenses, growth, leave, requests, tracked};
use portal_engine::calendar::calendar_days;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};

/// The longest time approvals are handed over.
const SPAN_MAX: i64 = 366;
const NOT_FOUND: &str = "Hand-over not found";

fn flag(r: &RecordView, key: &str) -> bool {
    r.values.get(key).and_then(Value::as_bool) == Some(true)
}

/// Does this hand-over work on `day`?
fn runs(d: &RecordView, day: &str) -> bool {
    !flag(d, "ended")
        && text(&d.values, "startDate").is_some_and(|s| s.as_str() <= day)
        && text(&d.values, "endDate").is_some_and(|e| e.as_str() >= day)
}

/// The managers this person stands in for today.
async fn stands_in_for(me: &Me<'_>) -> ApiResult<Vec<String>> {
    let today = store::today(me.records, me.org).await;
    Ok(
        store::owned_by(me.records, me.org, "delegations", "toEmail", me.email)
            .await?
            .iter()
            .filter(|d| runs(d, &today))
            .filter_map(|d| text(&d.values, "fromEmail"))
            .collect(),
    )
}

/// The people whose leave and requests this person answers: their own reports, and those of the managers they stand
/// in for today. Never themselves.
pub async fn answers_for(me: &Me<'_>) -> ApiResult<Vec<RecordView>> {
    let profiles = store::every(me.records, me.org, "profiles").await?;
    let mut bosses = vec![me.email.to_owned()];
    bosses.extend(stands_in_for(me).await?);
    Ok(profiles
        .iter()
        .filter(|p| {
            let boss = text(&p.values, "managerEmail").unwrap_or_default();
            let own = text(&p.values, "email").is_some_and(|e| same_email(&e, me.email));
            !own && bosses.iter().any(|b| same_email(b, &boss))
        })
        .cloned()
        .collect())
}

/// The people who report to this person, without anyone's hand-over.
pub async fn own_reports(me: &Me<'_>) -> ApiResult<Vec<RecordView>> {
    let profiles = store::every(me.records, me.org, "profiles").await?;
    Ok(store::reports_of(&profiles, me.email)
        .into_iter()
        .filter(|p| !text(&p.values, "email").is_some_and(|e| same_email(&e, me.email)))
        .cloned()
        .collect())
}

pub fn emails(people: &[RecordView]) -> Vec<String> {
    people
        .iter()
        .filter_map(|p| text(&p.values, "email"))
        .collect()
}

/// Records of `module` about `people` (their emails), without those HR took back.
pub async fn about(me: &Me<'_>, module: &str, people: &[String]) -> ApiResult<Vec<RecordView>> {
    if people.is_empty() {
        return Ok(Vec::new());
    }
    Ok(store::every(me.records, me.org, module)
        .await?
        .into_iter()
        .filter(|r| leave::holds(people, r) && !store::removed(r))
        .collect())
}

/// Who answers for `person` today: the manager, and whoever the manager handed over to.
pub async fn deciders(records: &Records, org: &str, person: &RecordView) -> ApiResult<Vec<String>> {
    let profiles = store::every(records, org, "profiles").await?;
    let Some(manager) =
        notices::manager_of(&profiles, person).and_then(|m| text(&m.values, "email"))
    else {
        return Ok(Vec::new());
    };
    let today = store::today(records, org).await;
    let own = text(&person.values, "email").unwrap_or_default();
    let mut out: Vec<String> = store::owned_by(records, org, "delegations", "fromEmail", &manager)
        .await?
        .iter()
        .filter(|d| runs(d, &today))
        .filter_map(|d| text(&d.values, "toEmail"))
        .collect();
    out.insert(0, manager);
    out.retain(|e| !same_email(e, &own));
    out.dedup_by(|a, b| same_email(a, b));
    Ok(out)
}

/// How the person signs an answer.
pub async fn signature(me: &Me<'_>) -> ApiResult<String> {
    Ok(me
        .profile()
        .await?
        .and_then(|p| text(&p.values, "name"))
        .unwrap_or_else(|| me.email.to_owned()))
}

/// Saves the manager's answer on a report's leave or request: the saved record, who answered and what.
pub async fn answer(
    me: &Me<'_>,
    module: &str,
    r: &RecordView,
    input: &TeamDecision,
) -> ApiResult<(RecordView, String, String)> {
    let (decision, note) = rules::check_decision(input).map_err(ApiError::invalid)?;
    let by = signature(me).await?;
    let set = store::set([
        ("managerDecision", json!(decision)),
        ("managerNote", json!(note)),
        ("managerBy", json!(by)),
        ("managerAt", json!(rules::now_rfc3339())),
    ]);
    Ok((me.save(module, r, set).await?, by, decision))
}

/// Approvals handed over to a colleague for some days.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HandOver {
    pub to_email: Option<String>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub note: Option<String>,
}

pub async fn hand_over(me: &Me<'_>, input: &HandOver) -> ApiResult<RecordView> {
    if own_reports(me).await?.is_empty() {
        return Err(refuse(
            "Nobody reports to you, so there is nothing to hand over",
        ));
    }
    let today = store::today(me.records, me.org).await;
    let mut p = Problems::default();
    let to = p.email("toEmail", input.to_email.as_ref());
    let start = p.day("startDate", input.start_date.as_ref());
    let end = p.day("endDate", input.end_date.as_ref());
    let note = p.longest("note", input.note.as_ref(), REASON_MAX);
    if !start.is_empty() && start < today {
        p.fail("startDate", "Choose today or a later day");
    }
    if !start.is_empty() && !end.is_empty() {
        if end < start {
            p.fail("endDate", "The last day cannot be before the first day");
        } else if calendar_days(&start, &end) > SPAN_MAX {
            p.fail("endDate", "Hand over for at most a year");
        }
    }
    let colleague = store::profile_of(me.records, me.org, &to)
        .await?
        .filter(|c| !store::exited(c));
    if !to.is_empty() && same_email(&to, me.email) {
        p.fail("toEmail", "Choose someone else");
    } else if !to.is_empty() && colleague.is_none() {
        p.fail("toEmail", "Nobody who works here has this email");
    }
    p.done()?;
    let made = me
        .alone("hand-over", async {
            let mine = me.mine("delegations").await?;
            let clashes = mine.iter().any(|d| {
                !flag(d, "ended")
                    && text(&d.values, "startDate").is_some_and(|s| s <= end)
                    && text(&d.values, "endDate").is_some_and(|e| e >= start)
            });
            if clashes {
                return Err(clash(
                    "You already handed over your approvals in these days",
                ));
            }
            let values = store::set([
                ("fromEmail", json!(me.email)),
                ("toEmail", json!(to)),
                ("startDate", json!(start)),
                ("endDate", json!(end)),
                ("note", json!(note)),
                ("ended", json!(false)),
            ]);
            let actor = me.actor();
            me.records
                .create(me.org, "delegations", &values, None, &actor)
                .await
        })
        .await?;
    let by = signature(me).await?;
    let said = note.map_or(String::new(), |n| format!(" Note: {n}"));
    let n = Notice {
        kind: "request",
        subject: format!("{by} handed over approvals to you"),
        text: format!(
            "From {} to {} you answer the leave and the requests of the people who report to {by}.{said}",
            rules::day_name(&start),
            rules::day_name(&end)
        ),
        link: notices::link("employee", me.org, "team"),
    };
    notices::tell_after(me, &format!("hand-over:{}", made.id), &[to], &n).await;
    Ok(made)
}

/// Takes the approvals back before the last day.
pub async fn take_back(me: &Me<'_>, id: &str) -> ApiResult<RecordView> {
    let d = me.own_record("delegations", id, NOT_FOUND).await?;
    let today = store::today(me.records, me.org).await;
    if flag(&d, "ended") || text(&d.values, "endDate").is_some_and(|e| e < today) {
        return Err(refuse("This hand-over is already over"));
    }
    me.save("delegations", &d, store::set([("ended", json!(true))]))
        .await
}

/// Own hand-overs, whom they may go to, and whom this person stands in for today.
pub async fn hand_overs(me: &Me<'_>) -> ApiResult<Value> {
    let today = store::today(me.records, me.org).await;
    let items: Vec<Value> = me
        .mine("delegations")
        .await?
        .iter()
        .map(|d| {
            let mut v = store::view(d);
            let over = flag(d, "ended") || text(&d.values, "endDate").is_some_and(|e| e < today);
            let state = if over {
                "over"
            } else if runs(d, &today) {
                "running"
            } else {
                "planned"
            };
            v["state"] = json!(state);
            v
        })
        .collect();
    let mut colleagues: Vec<Value> = store::every(me.records, me.org, "profiles")
        .await?
        .iter()
        .filter(|p| !store::exited(p))
        .filter(|p| !text(&p.values, "email").is_some_and(|e| same_email(&e, me.email)))
        .map(person)
        .collect();
    colleagues.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({
        "items": items,
        "colleagues": colleagues,
        "standsInFor": stands_in_for(me).await?,
        "reports": own_reports(me).await?.len(),
        "today": today,
    }))
}

/// What waits for this person's answer.
pub struct Waiting {
    pub leave: Vec<RecordView>,
    pub requests: Vec<RecordView>,
    pub expenses: Vec<RecordView>,
    pub reviews: Vec<RecordView>,
    /// Open checklist steps of a manager: `{ checklist, employeeName, key, label, due, late }`.
    pub steps: Vec<Value>,
}

impl Waiting {
    pub fn count(&self) -> usize {
        self.leave.len()
            + self.requests.len()
            + self.expenses.len()
            + self.reviews.len()
            + self.steps.len()
    }
}

pub async fn waiting(me: &Me<'_>) -> ApiResult<Waiting> {
    let all = emails(&answers_for(me).await?);
    let own = emails(&own_reports(me).await?);
    let open = |rows: Vec<RecordView>, keep: fn(&RecordView) -> bool| {
        rows.into_iter().filter(keep).collect::<Vec<_>>()
    };
    Ok(Waiting {
        leave: open(
            about(me, "leave-requests", &all).await?,
            leave::waits_for_manager,
        ),
        requests: open(
            about(me, "requests", &all).await?,
            requests::waits_for_manager,
        ),
        expenses: open(
            about(me, "expense-claims", &all).await?,
            expenses::waits_for_manager,
        ),
        reviews: open(about(me, "reviews", &own).await?, |r| {
            status_is(r, "manager-review")
        }),
        steps: checklists::manager_steps(me, &all).await?,
    })
}

/// The manager's page: the people with today's attendance and leave, how their goals, trainings and reviews stand,
/// and what waits for an answer.
pub async fn overview(me: &Me<'_>) -> ApiResult<Value> {
    let today = store::today(me.records, me.org).await;
    let people = answers_for(me).await?;
    let own = emails(&own_reports(me).await?);
    let all = emails(&people);
    let away: Vec<RecordView> = about(me, "leave-requests", &all)
        .await?
        .into_iter()
        .filter(|r| status_is(r, "approved") && leave::covers(r, &today))
        .collect();
    let marks = attendance::marks_of_day(me, &today).await?;
    let growth = growth::of_team(me, &own).await?;
    let members: Vec<Value> = people
        .iter()
        .map(|p| {
            let email = text(&p.values, "email").unwrap_or_default();
            let mut v = person(p);
            v["direct"] = json!(own.iter().any(|e| same_email(e, &email)));
            let here = std::slice::from_ref(&email);
            v["onLeave"] = json!(away.iter().any(|r| leave::holds(here, r)));
            v["attendance"] = json!(marks.get(&email.to_lowercase()));
            v["status"] = json!(text(&p.values, "status"));
            v
        })
        .collect();
    let w = waiting(me).await?;
    Ok(json!({
        "today": today,
        "members": members,
        "goals": store::views(&growth.goals),
        "trainings": store::views(&growth.trainings),
        "reviews": store::views(&growth.reviews),
        "standsInFor": stands_in_for(me).await?,
        // Off-computer time is answered in the Time Tracker, by those who may open it.
        "timeApprovals": tracked::opens(me).await?.then(|| notices::link("tracker", me.org, "approvals")),
        "waiting": {
            "leave": store::views(&w.leave), "requests": store::views(&w.requests),
            "expenses": store::views(&w.expenses), "reviews": store::views(&w.reviews), "steps": w.steps,
        },
    }))
}
