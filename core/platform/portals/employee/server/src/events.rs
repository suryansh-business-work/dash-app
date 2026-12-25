//! What other portals' events mean for a person here, after the reactions of the definition wrote the records: copies
//! of HR's attendance and checklists, of the announcements, Legal's policies and the tracked hours, and a notice for what HR or Finance decided. Every
//! notice has the event's id in its key, so an event that arrives twice tells once.

use crate::notices::{self, Notice};
use crate::rules::{self, same_email, text};
use crate::{
    attendance, bell, checklists, expenses, growth, meetings, news, people, policies, requests,
    signing, store, team, tracked,
};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::{Actor, RecordView, Records};
use serde_json::{Map, Value};

/// HR's payroll runs; no record here follows them, so the extension binds them itself.
pub const PAYROLL_DRAFTED: &str = "hr.payroll-runs.created";
pub const PAYROLL_CHANGED: &str = "hr.payroll-runs.updated";
/// A notice that HR wrote to some people.
const HR_NOTICE: &str = "hr.notices.created";
/// A notice that a workflow wrote to one person.
const WORKFLOW_NOTICE: &str = "workflows.notices.created";
/// Who HR's own schedule writes as.
const DRAFTED_BY: &str = "hr@schedule";

/// Events that no reaction of the definition names.
pub fn bindings() -> Vec<String> {
    [
        PAYROLL_DRAFTED,
        PAYROLL_CHANGED,
        HR_NOTICE,
        WORKFLOW_NOTICE,
        bell::WRITTEN,
    ]
    .iter()
    .chain(&attendance::EVENTS)
    .chain(&checklists::EVENTS)
    .chain(&meetings::EVENTS)
    .chain(&news::EVENTS)
    .chain(&people::EVENTS)
    .chain(&policies::EVENTS)
    .chain(&signing::EVENTS)
    .chain(&tracked::EVENTS)
    .chain(&requests::EVENTS)
    .chain(&expenses::EVENTS)
    .map(|k| (*k).to_owned())
    .collect()
}

pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    handle(records, ev).await.map_err(|e| e.message)
}

async fn handle(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let kind = ev.kind.as_str();
    let actor = Actor {
        email: notices::SYSTEM.into(),
        hops: ev.hops + 1,
    };
    if attendance::EVENTS.contains(&kind) {
        return attendance::on_event(records, ev, &actor).await;
    }
    if news::EVENTS.contains(&kind) {
        return news::on_event(records, ev).await;
    }
    if meetings::EVENTS.contains(&kind) {
        return meetings::on_event(records, ev).await;
    }
    if policies::EVENTS.contains(&kind) {
        return policies::on_event(records, ev).await;
    }
    if signing::EVENTS.contains(&kind) {
        return signing::on_event(records, ev, actor.hops).await;
    }
    if tracked::EVENTS.contains(&kind) {
        return tracked::on_event(records, ev).await;
    }
    if people::EVENTS.contains(&kind) {
        return people::on_event(records, ev, actor.hops).await;
    }
    if kind == HR_NOTICE {
        return people::hr_notice(records, ev, actor.hops).await;
    }
    if kind == bell::WRITTEN {
        return bell::written(records, ev, actor.hops).await;
    }
    if kind == WORKFLOW_NOTICE {
        return people::workflow_notice(records, ev, actor.hops).await;
    }
    if checklists::EVENTS.contains(&kind) {
        checklists::on_event(records, ev, &actor).await?;
        people::checklist_done(records, ev, actor.hops).await?;
    }
    let mine = format!("event:{}", ev.id);
    let mut told: Vec<(String, Told)> = Vec::new();
    if let Some(one) = notice_of(records, ev).await? {
        told.push((mine.clone(), one));
    }
    if let Some((key, one)) = people_notice(records, ev).await? {
        told.push((key.unwrap_or_else(|| mine.clone()), one));
    }
    if requests::EVENTS.contains(&kind) {
        let decided = changed(ev, "status");
        for one in requests::on_event(records, ev, &values_of(ev), decided).await? {
            told.push((mine.clone(), one));
        }
    }
    if expenses::EVENTS.contains(&kind)
        && let Some(one) = expenses::on_event(records, ev).await?
    {
        told.push((mine.clone(), one));
    }
    for (key, (to, n)) in told {
        notices::tell(records, &ev.org_id, &key, &to, &n, actor.hops).await?;
    }
    Ok(())
}

fn values_of(ev: &Envelope) -> Map<String, Value> {
    let values = ev.data.get("values").and_then(Value::as_object);
    values.cloned().unwrap_or_default()
}

/// What HR did with a person's goals, trainings, reviews, records and checklists, with the key that tells it once (the
/// event's own without one).
async fn people_notice(
    records: &Records,
    ev: &Envelope,
) -> ApiResult<Option<(Option<String>, Told)>> {
    let values = values_of(ev);
    let status = text(&values, "status").unwrap_or_default();
    let title = text(&values, "title").unwrap_or_default();
    let new = ev.kind.ends_with(".created");
    let news = |kind: &'static str, section: &str, subject: String, said: String| {
        let n = Notice {
            kind,
            subject,
            text: said,
            link: notices::link("employee", &ev.org_id, section),
        };
        let to: Vec<String> = text(&values, "employee").into_iter().collect();
        Some((None, (to, n)))
    };
    Ok(match ev.kind.as_str() {
        "hr.goals.created" | "hr.goals.updated"
            if status == "active" && (new || changed(ev, "status")) =>
        {
            let said =
                format!("HR set you a goal: \"{title}\". Tell how far you are on the Goals page.");
            news("growth", "goals", format!("New goal: {title}"), said)
        }
        "hr.trainings.created" if status != "completed" => {
            let said = format!("HR gave you a training: \"{title}\".");
            news(
                "growth",
                "trainings",
                format!("New training: {title}"),
                said,
            )
        }
        "hr.documents.created" | "hr.documents.updated"
            if (new || changed(ev, "shared"))
                && values.get("shared") != Some(&Value::Bool(false)) =>
        {
            let said = format!("HR added \"{title}\" to your records.");
            news(
                "record",
                "records",
                format!("New on your records: {title}"),
                said,
            )
        }
        "hr.reviews.created" | "hr.reviews.updated" => review_notice(records, ev).await?,
        "hr.checklists.created" => checklist_notice(records, ev).await?,
        _ => None,
    })
}

async fn review_notice(
    records: &Records,
    ev: &Envelope,
) -> ApiResult<Option<(Option<String>, Told)>> {
    let source = format!("hr.reviews:{}", ev.data["id"].as_str().unwrap_or_default());
    let Some(r) = records
        .find_by_source(&ev.org_id, "reviews", &source)
        .await?
    else {
        return Ok(None);
    };
    if !ev.kind.ends_with(".created") && !changed(ev, "status") {
        return Ok(None);
    }
    if store::status_is(&r, "completed") {
        return Ok(Some((
            Some(growth::done_key(&r)),
            growth::finished(&ev.org_id, &r),
        )));
    }
    if !growth::waits_for_self(&r) {
        return Ok(None);
    }
    let cycle = text(&r.values, "title").unwrap_or_default();
    let n = Notice {
        kind: "growth",
        subject: format!("Write your part of the review: {cycle}"),
        text: format!(
            "Your review {cycle} has started. Write your own part, then your manager writes theirs."
        ),
        link: notices::link("employee", &ev.org_id, "reviews"),
    };
    let to = text(&r.values, "employee").into_iter().collect();
    Ok(Some((Some(format!("review-open:{source}")), (to, n))))
}

/// The person and their manager hear of a new checklist when some of its steps are theirs.
async fn checklist_notice(
    records: &Records,
    ev: &Envelope,
) -> ApiResult<Option<(Option<String>, Told)>> {
    let source = format!(
        "hr.checklists:{}",
        ev.data["id"].as_str().unwrap_or_default()
    );
    let Some(r) = records
        .find_by_source(&ev.org_id, "checklists", &source)
        .await?
    else {
        return Ok(None);
    };
    let steps = checklists::steps_of(&r);
    let has = |owner: &str| steps.iter().any(|s| s.owner == owner);
    let email = text(&r.values, "employee").unwrap_or_default();
    let mut to = Vec::new();
    if has("manager")
        && let Some(p) = store::profile_of(records, &ev.org_id, &email).await?
    {
        to = team::deciders(records, &ev.org_id, &p).await?;
    }
    if has("employee") {
        to.push(email);
    }
    let who = notices::name_of(&r.values, "employeeName", "employee");
    let title = text(&r.values, "title").unwrap_or_default();
    let n = Notice {
        kind: "checklist",
        subject: format!("Checklist for {who}: {title}"),
        text: format!(
            "HR started the checklist \"{title}\" for {who}. Some of its steps are yours."
        ),
        link: notices::link("employee", &ev.org_id, "checklists"),
    };
    Ok(Some((None, (to, n))))
}

fn changed(ev: &Envelope, key: &str) -> bool {
    ev.data
        .get("changed")
        .and_then(Value::as_array)
        .is_some_and(|c| c.iter().any(|k| k == key))
}

/// Our own record that the event's record was made from (`employee.leave-requests:<id>`).
async fn origin(records: &Records, ev: &Envelope, module: &str) -> ApiResult<Option<RecordView>> {
    let id = ev
        .data
        .get("source")
        .and_then(Value::as_str)
        .and_then(|s| s.strip_prefix(&format!("employee.{module}:")));
    match id {
        Some(id) => records.get(&ev.org_id, module, id).await,
        None => Ok(None),
    }
}

/// Who is told what.
type Told = (Vec<String>, Notice);

/// Owners and admins hear what happens to a payroll run without them: a draft made on schedule, and what Finance
/// answered.
async fn run_notice(records: &Records, ev: &Envelope) -> ApiResult<Option<Told>> {
    let values = &ev.data["values"];
    let said = |key: &str| values[key].as_str().unwrap_or_default();
    let month = rules::month_name(said("month"));
    let (subject, text) = if ev.kind == PAYROLL_DRAFTED {
        if ev.actor != DRAFTED_BY {
            return Ok(None);
        }
        (
            format!("The payroll of {month} is drafted"),
            format!("HR prepared the payroll of {month} on schedule. Check and approve it."),
        )
    } else if changed(ev, "paidAt") && !said("paidAt").is_empty() {
        (
            format!("Every salary of {month} is paid"),
            format!("Finance has paid every salary of the payroll of {month}."),
        )
    } else if changed(ev, "returnNote") && !said("returnNote").is_empty() {
        (
            format!("The payroll of {month} came back"),
            format!(
                "The payroll of {month} was returned and is a draft again. Note: {}",
                said("returnNote")
            ),
        )
    } else {
        return Ok(None);
    };
    let id = ev.data["id"].as_str().unwrap_or_default();
    let n = Notice {
        kind: "salary",
        subject,
        text,
        link: format!("{}?run={id}", notices::link("hr", &ev.org_id, "payroll")),
    };
    let to = notices::admins(records, &ev.org_id, &ev.actor).await?;
    Ok(Some((to, n)))
}

async fn notice_of(records: &Records, ev: &Envelope) -> ApiResult<Option<Told>> {
    if [PAYROLL_DRAFTED, PAYROLL_CHANGED].contains(&ev.kind.as_str()) {
        return run_notice(records, ev).await;
    }
    let empty = Map::new();
    let values = ev
        .data
        .get("values")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let status = text(values, "status").unwrap_or_default();
    let org = ev.org_id.as_str();
    let page = |section: &str| notices::link("employee", org, section);
    let decided = changed(ev, "status");
    let found = match ev.kind.as_str() {
        "hr.leave.updated" if decided => {
            let Some(r) = origin(records, ev, "leave-requests").await? else {
                return Ok(None);
            };
            let to = text(&r.values, "employee").unwrap_or_default();
            let did = match status.as_str() {
                "approved" => "approved",
                "rejected" => "declined",
                // HR's copy of a request that the person cancelled here says nothing new.
                "cancelled" if !same_email(&ev.actor, &to) => "cancelled",
                _ => return Ok(None),
            };
            let n = Notice {
                kind: "leave",
                subject: format!("Your leave was {did}"),
                text: format!(
                    "HR {did} your leave for {}.{}",
                    notices::days_text(&r.values),
                    notices::said(values, "decisionNote")
                ),
                link: page("leave"),
            };
            (to, n)
        }
        "hr.payroll-lines.updated"
            if changed(ev, "published")
                && values.get("published").and_then(Value::as_bool) == Some(true) =>
        {
            let month = rules::month_name(&text(values, "month").unwrap_or_default());
            let n = Notice {
                kind: "salary",
                subject: format!("Your payslip for {month} is ready"),
                text: format!("HR released your payslip for {month}. Open it in the portal."),
                link: page("payslips"),
            };
            (text(values, "employeeEmail").unwrap_or_default(), n)
        }
        "hr.payroll-lines.updated"
            if changed(ev, "payStatus")
                && text(values, "payStatus").as_deref() == Some("paid")
                && values.get("published").and_then(Value::as_bool) == Some(true) =>
        {
            let month = rules::month_name(&text(values, "month").unwrap_or_default());
            let n = Notice {
                kind: "salary",
                subject: format!("Your salary for {month} is paid"),
                text: format!(
                    "Your salary for {month} was sent to your account. The payslip in the portal has the bank's reference."
                ),
                link: page("payslips"),
            };
            (text(values, "employeeEmail").unwrap_or_default(), n)
        }
        "hr.bank-requests.updated" if decided => {
            let Some(r) = origin(records, ev, "bank-changes").await? else {
                return Ok(None);
            };
            let said = match status.as_str() {
                "approved" => "HR approved it. Your next salary goes to the new account.",
                // Turning down a change that its owner took back says nothing new.
                "rejected" if text(&r.values, "status").as_deref() != Some("withdrawn") => {
                    "HR turned it down. Your salary account stays as it was."
                }
                _ => return Ok(None),
            };
            let n = Notice {
                kind: "bank",
                subject: format!("Your bank account change was {status}"),
                text: format!("{said}{}", notices::said(values, "decisionNote")),
                link: page("bank"),
            };
            (text(&r.values, "employee").unwrap_or_default(), n)
        }
        "hr.targets.created" if status == "assigned" => {
            let title = text(values, "title").unwrap_or_default();
            let month = rules::month_name(&text(values, "month").unwrap_or_default());
            let n = Notice {
                kind: "target",
                subject: format!("New target: {title}"),
                text: format!("You have a new target for {month}: {title}."),
                link: page("targets"),
            };
            (text(values, "employee").unwrap_or_default(), n)
        }
        "hr.targets.updated" if decided && status == "reviewed" => {
            let title = text(values, "title").unwrap_or_default();
            let n = Notice {
                kind: "target",
                subject: format!("Your target was reviewed: {title}"),
                text: format!(
                    "HR reviewed your report on \"{title}\".{}",
                    notices::said(values, "reviewNote")
                ),
                link: page("targets"),
            };
            (text(values, "employee").unwrap_or_default(), n)
        }
        "finance.expenses.updated" if decided => {
            let Some(r) = origin(records, ev, "expense-claims").await? else {
                return Ok(None);
            };
            if !matches!(status.as_str(), "approved" | "rejected" | "paid")
                || (status == "rejected"
                    && text(&r.values, "status").as_deref() == Some("withdrawn"))
            {
                return Ok(None);
            }
            let what = text(&r.values, "description").unwrap_or_default();
            let number = text(&r.values, "claimNumber").map_or(String::new(), |n| format!("{n} "));
            let n = Notice {
                kind: "expense",
                subject: format!("Your expense claim was {status}: {what}"),
                text: format!(
                    "Finance marked your claim {number}\"{what}\" as {status}.{}",
                    notices::said(values, "reviewNote")
                ),
                link: page("expenses"),
            };
            (text(&r.values, "employee").unwrap_or_default(), n)
        }
        _ => return Ok(None),
    };
    let (to, n) = found;
    Ok((!to.is_empty()).then(|| (vec![to], n)))
}
