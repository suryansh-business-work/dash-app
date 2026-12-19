//! What the person sees first: who they are to the portal, the home page in one answer, the month calendar and their
//! own contact details.

use crate::leave;
use crate::notices;
use crate::pay;
use crate::rules::{self, ContactInput, same_email, text};
use crate::store::{self, Me, changed_under_you, status_is, view, views};
use crate::{checklists, growth, news, people, policies, targets, team};
use portal_engine::calendar::add_days;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::RecordView;
use serde_json::{Value, json};

/// How far ahead the home page looks for a holiday.
const AHEAD_DAYS: i64 = 366;
const FEW: usize = 5;
const NEWS: usize = 3;

const EMERGENCY: [&str; 3] = ["emergencyName", "emergencyRelation", "emergencyPhone"];

/// The person's own record as the pages show it. The emergency contact's parts count only while HR's line still says
/// the same; HR may have changed it since.
fn own_view(p: &RecordView) -> Value {
    let mut p = p.clone();
    if rules::emergency_line(&p.values) != text(&p.values, "emergencyContact") {
        for key in EMERGENCY {
            p.values.insert(key.into(), Value::Null);
        }
    }
    view(&p)
}

pub async fn me(me: &Me<'_>) -> ApiResult<Value> {
    let profiles = store::every(me.records, me.org, "profiles").await?;
    let profile = me.profile().await?;
    let today = store::today(me.records, me.org).await;
    let (rules, _) = people::days_of(me, &today, &today).await?;
    let not_here = people::of(me.records, me.org, me.email)
        .await?
        .not_offered();
    let types: Vec<Value> = store::every(me.records, me.org, "leave-types")
        .await?
        .iter()
        .filter(|t| t.values.get("active").and_then(Value::as_bool) != Some(false))
        .filter(|t| text(&t.values, "code").is_none_or(|c| !not_here.contains(&c)))
        .map(view)
        .collect();
    let manager = profile
        .as_ref()
        .and_then(|p| notices::manager_of(&profiles, p))
        .and_then(|m| text(&m.values, "name"));
    Ok(json!({
        "profile": profile.as_ref().map(own_view),
        "managerName": manager,
        "balances": profile.as_ref().and_then(store::balances_of),
        "rules": {
            "weeklyOffs": rules.weekly_offs,
            "leaveYearStartMonth": rules.leave_year_start_month,
            "backdateDays": rules.backdate_days,
        },
        "leaveTypes": types,
        "work": people::own(me).await?,
        "reports": team::answers_for(me).await?.len(),
    }))
}

pub async fn save_contact(me: &Me<'_>, input: &ContactInput) -> ApiResult<Value> {
    let profile = me
        .working("Your employment has ended, so your record is read-only")
        .await?;
    let mut set = rules::check_contact(input).map_err(ApiError::invalid)?;
    if input.version.is_some_and(|v| v != profile.version) {
        return Err(changed_under_you());
    }
    let line = rules::emergency_line(&set);
    let before = text(&profile.values, "emergencyContact");
    let was_ours = before.is_some() && rules::emergency_line(&profile.values) == before;
    // Left empty, a contact that HR wrote as one line stays; one that was filled in here goes.
    if line.is_some() || was_ours {
        set.insert("emergencyContact".into(), json!(line));
    }
    set.insert("contactUpdatedAt".into(), json!(rules::now_rfc3339()));
    Ok(own_view(&me.save("profiles", &profile, set).await?))
}

/// What the person still has to do: trainings, their part of a review, steps of a checklist, policies and papers.
async fn to_do(me: &Me<'_>, today: &str) -> ApiResult<Vec<Value>> {
    let row = |kind: &str, id: &str, title: Option<String>, date: Option<String>| {
        let late = date.as_deref().is_some_and(|d| d < today);
        json!({ "kind": kind, "id": id, "title": title, "date": date, "late": late })
    };
    let of = |kind: &str, r: &RecordView| {
        row(
            kind,
            &r.id,
            text(&r.values, "title"),
            text(&r.values, "dueDate"),
        )
    };
    let mut out: Vec<Value> = me
        .mine("trainings")
        .await?
        .iter()
        .filter(|t| !status_is(t, "completed"))
        .map(|t| of("training", t))
        .collect();
    let reviews = me.mine("reviews").await?;
    let waiting = reviews.iter().filter(|r| growth::waits_for_self(r));
    out.extend(waiting.map(|r| of("review", r)));
    let steps = checklists::own_steps(me).await?;
    out.extend(steps.into_iter().map(|(list, s)| {
        let id = format!("{}:{}", list.id, s.key);
        row("step", &id, Some(s.label), Some(s.due))
    }));
    for (kind, id, title, until) in policies::to_do(me).await? {
        out.push(row(kind, &id, Some(title), until));
    }
    // Without a day last.
    out.sort_by_key(|v| v["date"].as_str().unwrap_or("9999").to_owned());
    Ok(out)
}

/// A target that waits for its report, on the home page and the calendar.
fn due_view(t: &RecordView, day: &str, late: bool) -> Value {
    json!({ "id": t.id, "title": text(&t.values, "title"), "date": day, "late": late })
}

pub async fn home(me: &Me<'_>) -> ApiResult<Value> {
    let today = store::today(me.records, me.org).await;
    let profile = me.profile().await?;
    let (all_notices, unread) = notices::list(me).await?;
    let month = &today[..7];
    let all_targets = me.mine("targets").await?;
    let window = store::work_rules(me.records, me.org).await?.reminders;
    let due: Vec<Value> = targets::waiting(&all_targets)
        .into_iter()
        .filter(|(_, day)| window.is_some_and(|w| rules::remind_on(&today, day, w)))
        .map(|(t, day)| due_view(t, &day, day < today))
        .collect();
    let targets: Vec<RecordView> = all_targets
        .into_iter()
        .filter(|t| text(&t.values, "month").as_deref() == Some(month))
        .collect();
    let payslip = me.mine("payslips").await?.into_iter().next();
    let mut upcoming: Vec<RecordView> = me
        .mine("leave-requests")
        .await?
        .into_iter()
        .filter(|r| leave::is_live(r) && text(&r.values, "endDate").is_some_and(|d| d >= today))
        .collect();
    upcoming.sort_by_key(|r| text(&r.values, "startDate"));
    let waiting = team::waiting(me).await?;
    let news = news::list(me).await?;
    let until = add_days(&today, AHEAD_DAYS);
    let (_, holidays) = people::days_of(me, &today, &until).await?;
    let claims: Vec<RecordView> = me.mine("expense-claims").await?;
    let count = |status: &str| claims.iter().filter(|c| status_is(c, status)).count();
    Ok(json!({
        "profile": profile.as_ref().map(own_view),
        "balances": profile.as_ref().and_then(store::balances_of),
        "unread": unread,
        "notices": views(&all_notices[..all_notices.len().min(FEW)]),
        "targets": views(&targets),
        "targetsDue": due,
        "payslip": payslip.as_ref().map(view),
        "upcoming": views(&upcoming[..upcoming.len().min(FEW)]),
        "teamWaiting": waiting.leave.len(),
        "approvals": waiting.count(),
        "news": news.iter().take(NEWS).map(news::News::view).collect::<Vec<_>>(),
        "toDo": to_do(me, &today).await?,
        "nextHoliday": holidays.iter().find(|h| !h.2).or(holidays.first())
            .map(|(date, name, optional)| json!({ "date": date, "name": name, "optional": optional })),
        "claims": { "submitted": count("submitted"), "approved": count("approved") },
    }))
}

/// One month: holidays, weekly offs, leave of the person, their reports and their manager's other reports, and the
/// person's own pay days and targets to report on.
pub async fn calendar(me: &Me<'_>, month: Option<String>) -> ApiResult<Value> {
    let today = store::today(me.records, me.org).await;
    let month = month.unwrap_or_else(|| today[..7].to_owned());
    let (from, to) = rules::month_range(&month).ok_or_else(|| {
        let mut e = portal_engine::values::FieldErrors::new();
        e.insert("month".into(), "Use a YYYY-MM month".into());
        ApiError::invalid(e)
    })?;
    let (records, org) = (me.records, me.org);
    let (rules, holidays) = people::days_of(me, &from, &to).await?;
    let profiles = store::every(records, org, "profiles").await?;
    let email_is =
        |p: &RecordView, e: &str| text(&p.values, "email").is_some_and(|x| same_email(&x, e));
    let mine = profiles.iter().find(|p| email_is(p, me.email));
    let emails = |boss: &str| {
        store::reports_of(&profiles, boss)
            .iter()
            .filter_map(|p| text(&p.values, "email"))
            .collect::<Vec<_>>()
    };
    let mut people: Vec<String> = vec![me.email.to_owned()];
    people.extend(emails(me.email));
    if let Some(manager) = mine.and_then(|p| text(&p.values, "managerEmail")) {
        people.extend(emails(&manager));
    }
    let name_of = |e: &str| {
        profiles
            .iter()
            .find(|p| email_is(p, e))
            .and_then(|p| text(&p.values, "name"))
    };
    let mut leave: Vec<Value> = store::every(records, org, "leave-requests")
        .await?
        .iter()
        .filter(|r| leave::is_live(r) && leave::holds(&people, r))
        .filter_map(|r| {
            let start = text(&r.values, "startDate")?;
            let end = text(&r.values, "endDate")?;
            if start > to || end < from {
                return None;
            }
            let who = text(&r.values, "employee")?;
            Some(json!({
                "id": r.id,
                "from": start,
                "to": end,
                "name": text(&r.values, "employeeName").or_else(|| name_of(&who)).unwrap_or_else(|| who.clone()),
                "email": who,
                "status": text(&r.values, "status"),
                "leaveType": text(&r.values, "leaveType"),
                "halfDay": text(&r.values, "halfDay"),
                "mine": same_email(&who, me.email),
            }))
        })
        .collect();
    leave.sort_by(|a, b| a["from"].as_str().cmp(&b["from"].as_str()));
    let targets: Vec<Value> = targets::waiting(&me.mine("targets").await?)
        .into_iter()
        .filter(|(_, day)| *day >= from && *day <= to)
        .map(|(t, day)| due_view(t, &day, day < today))
        .collect();
    Ok(json!({
        "month": month,
        "today": today,
        "payDays": pay::days(me, mine, &rules, &month).await?,
        "targets": targets,
        "weeklyOffs": rules.weekly_offs,
        "holidays": holidays.iter().map(|(date, name, optional)| json!({ "date": date, "name": name, "optional": optional })).collect::<Vec<_>>(),
        "leave": leave,
    }))
}
