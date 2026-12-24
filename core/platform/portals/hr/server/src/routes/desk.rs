//! The HR desk's overview and the HR settings.

use super::desk_user;
use crate::rules::employee::{TemplateLine, template_problem};
use crate::rules::payroll::BLOCKING;
use crate::store::{self, Settings, b, n, opt, s, save, sweep_exits};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use portal_engine::calendar::add_days;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::pdf::unprintable;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};

/// People with a date (joining, last day, probation end) in the next 30 days, soonest first.
fn upcoming(
    people: &[RecordView],
    field: &str,
    today: &str,
    keep: impl Fn(&RecordView) -> bool,
) -> Vec<Value> {
    let until = add_days(today, 30);
    let mut out: Vec<(&str, Value)> = people
        .iter()
        .filter(|p| keep(p))
        .filter_map(|p| {
            let d = opt(&p.values, field)?;
            (d >= today && d <= until.as_str()).then(|| {
                (d, json!({ "id": p.id, "name": s(&p.values, "name"), "jobTitle": opt(&p.values, "jobTitle"), "date": d }))
            })
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(b.0));
    out.into_iter().map(|(_, v)| v).collect()
}

/// Head count by department, largest first; people without one come under an empty name.
fn departments(people: &[RecordView]) -> Vec<Value> {
    let mut sizes: BTreeMap<&str, usize> = BTreeMap::new();
    for p in people {
        if s(&p.values, "status") != "exited" {
            *sizes.entry(s(&p.values, "department").trim()).or_default() += 1;
        }
    }
    let mut rows: Vec<(&str, usize)> = sizes.into_iter().collect();
    // Stable: departments of one size stay in name order.
    rows.sort_by_key(|row| std::cmp::Reverse(row.1));
    rows.into_iter()
        .map(|(name, count)| json!({ "name": name, "count": count }))
        .collect()
}

/// Days of the year that come round again in the next 30 days (birthdays, work anniversaries), soonest first, with
/// how many years it makes. The first time is no anniversary.
fn coming_round(people: &[RecordView], field: &str, today: &str) -> Vec<Value> {
    let until = add_days(today, 30);
    let mut out: Vec<(String, Value)> = people
        .iter()
        .filter(|p| s(&p.values, "status") != "exited")
        .filter_map(|p| {
            let date = opt(&p.values, field)?;
            let (year, day) = (date.get(..4)?.parse::<i64>().ok()?, date.get(4..)?);
            let this: i64 = today[..4].parse().ok()?;
            let on = [this, this + 1]
                .into_iter()
                .map(|y| yearly(y, day))
                .find(|d| d.as_str() >= today && *d <= until)?;
            let years = on[..4].parse::<i64>().ok()? - year;
            let row = json!({ "id": p.id, "name": s(&p.values, "name"), "jobTitle": opt(&p.values, "jobTitle"), "date": on, "years": years });
            (years > 0).then_some((on, row))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.into_iter().map(|(_, v)| v).collect()
}

/// `day` ("-02-29") in `year`; 28 February where there is no 29th.
fn yearly(year: i64, day: &str) -> String {
    let date = format!("{year}{day}");
    if portal_engine::values::is_date(&date) {
        date
    } else {
        format!("{year}-02-28")
    }
}

/// Open people work: reviews, trainings, records that end soon, checklists, and today's attendance.
async fn people_work(
    records: &Records,
    org: &str,
    today: &str,
    working: usize,
) -> ApiResult<Value> {
    let none = Map::new();
    let open = |r: &RecordView| s(&r.values, "status") != "completed";
    let late = |r: &RecordView| opt(&r.values, "dueDate").is_some_and(|d| d < today);
    let reviews = records.all(org, "reviews", &none).await?;
    let trainings = records.all(org, "trainings", &none).await?;
    let until = add_days(today, 30);
    let mut ending: Vec<Value> = records
        .all(org, "documents", &none)
        .await?
        .iter()
        .filter(|d| opt(&d.values, "returnedOn").is_none())
        .filter_map(|d| {
            let on = opt(&d.values, "expiresOn").filter(|e| *e >= today && *e <= until.as_str())?;
            Some(json!({ "id": d.id, "title": s(&d.values, "title"), "employee": s(&d.values, "employee"), "date": on }))
        })
        .collect();
    ending.sort_by(|a, b| a["date"].as_str().cmp(&b["date"].as_str()));
    let (checklists, steps_late) = crate::checklists::open_counts(records, org, today).await?;
    let marks = crate::attendance::today_counts(records, org, today).await?;
    let labels = records.choices(org, "attendance", "status");
    let marked: usize = marks.values().sum();
    let attendance: Vec<Value> = labels
        .iter()
        .map(|(value, label)| json!({ "value": value, "label": label, "count": marks.get(value).copied().unwrap_or(0) }))
        .collect();
    Ok(json!({
        "reviewsOpen": reviews.iter().filter(|r| open(r)).count(),
        "reviewsLate": reviews.iter().filter(|r| open(r) && late(r)).count(),
        "trainingsOpen": trainings.iter().filter(|r| open(r)).count(),
        "trainingsLate": trainings.iter().filter(|r| open(r) && late(r)).count(),
        "checklistsOpen": checklists, "stepsLate": steps_late,
        "ending": ending,
        "attendance": { "marks": attendance, "unmarked": working.saturating_sub(marked) },
    }))
}

/// Members who were given the Employee portal but have no employee record, so it has nothing to show them.
async fn unrecorded(st: &AppState, org: &str, people: &[RecordView]) -> ApiResult<Vec<String>> {
    let known: HashSet<String> = people
        .iter()
        .map(|p| s(&p.values, "email").to_lowercase())
        .collect();
    let mut missing: Vec<String> = portal_engine::tenancy::members(&st.records.db, org)
        .await?
        .into_iter()
        .filter(|m| m.portals.iter().any(|p| p == "employee"))
        .map(|m| m.email.to_lowercase())
        .filter(|email| !known.contains(email))
        .collect();
    missing.sort();
    Ok(missing)
}

pub async fn overview(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    desk_overview(&st, &org, &actor).await.map(Json)
}

pub async fn desk_overview(st: &AppState, org: &str, actor: &Actor) -> ApiResult<Value> {
    let records = &st.records;
    sweep_exits(records, org, actor).await?;
    let day = store::today(records, org).await;
    let none = Map::new();
    let people = records.all(org, "employees", &none).await?;
    let count = |status: &str| {
        people
            .iter()
            .filter(|p| s(&p.values, "status") == status)
            .count()
    };
    let mut waiting = Map::new();
    waiting.insert("status".into(), json!("pending"));
    let pending_leave = records.all(org, "leave", &waiting).await?.len();
    let pending_bank = records.all(org, "bank-requests", &waiting).await?.len();
    let mut runs = records.all(org, "payroll-runs", &none).await?;
    runs.sort_by(|a, b| s(&b.values, "month").cmp(s(&a.values, "month")));
    let draft_runs = runs
        .iter()
        .filter(|r| s(&r.values, "status") == "draft")
        .count();
    let payroll = runs.first().map(|r| {
        json!({
            "id": r.id, "month": s(&r.values, "month"), "status": s(&r.values, "status"), "payOn": opt(&r.values, "payOn"),
            "net": n(&r.values, "net").unwrap_or(0.0), "blocking": n(&r.values, "blocking").unwrap_or(0.0),
        })
    });
    let settings = Settings::from(&store::settings(records, org, actor).await?);
    let due = super::payroll::due_months(&day, &settings, &runs);
    let mut holidays: Vec<Value> = records
        .all(org, "holidays", &none)
        .await?
        .iter()
        .filter(|h| s(&h.values, "date") >= day.as_str())
        .map(|h| json!({ "id": h.id, "name": s(&h.values, "name"), "date": s(&h.values, "date"), "optional": b(&h.values, "optional") }))
        .collect();
    holidays.sort_by(|a, b| a["date"].as_str().cmp(&b["date"].as_str()));
    holidays.truncate(5);
    let working = |p: &RecordView| s(&p.values, "status") != "exited";
    let month = &day[..7];
    let joined = people
        .iter()
        .filter(|p| {
            opt(&p.values, "joinDate").is_some_and(|d| d.starts_with(month) && d <= day.as_str())
        })
        .count();
    let left = people
        .iter()
        .filter(|p| !working(p) && s(&p.values, "exitDate").starts_with(month))
        .count();
    Ok(json!({
        "counts": {
            "headcount": count("onboarding") + count("active") + count("on-notice"),
            "onboarding": count("onboarding"), "active": count("active"), "onNotice": count("on-notice"), "exited": count("exited"),
            "pendingLeave": pending_leave, "pendingBank": pending_bank, "draftRuns": draft_runs,
            "joinedThisMonth": joined, "exitedThisMonth": left,
        },
        "departments": departments(&people),
        "unrecorded": unrecorded(st, org, &people).await?,
        "upcomingExits": upcoming(&people, "exitDate", &day, |p| s(&p.values, "status") == "on-notice"),
        "upcomingJoiners": upcoming(&people, "joinDate", &day, working),
        "probationEnding": upcoming(&people, "probationEndDate", &day, working),
        "birthdays": coming_round(&people, "dateOfBirth", &day),
        "anniversaries": coming_round(&people, "joinDate", &day),
        "work": people_work(records, org, &day, count("active") + count("on-notice")).await?,
        "holidays": holidays,
        "payroll": payroll,
        "dueMonths": due,
        "blockingIssues": BLOCKING,
    }))
}

pub async fn get_settings(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let records = &st.records;
    let settings = store::settings(records, &org, &actor).await?;
    let (next, _) = super::people::next_code(records, &org, &Settings::from(&settings)).await?;
    Ok(Json(json!({ "settings": settings, "nextCode": next })))
}

#[derive(Deserialize)]
pub struct SettingsBody {
    values: Map<String, Value>,
}

/// The settings a save may change.
const KEYS: [&str; 27] = [
    "payslipAddress",
    "payslipContact",
    "emailPayslips",
    "codePrefix",
    "codeDigits",
    "nextCode",
    "defaultNoticeDays",
    "probationMonths",
    "weeklyOffDays",
    "leaveYearStartMonth",
    "backdateDays",
    "trackingStartYear",
    "payTiming",
    "payDay",
    "draftLeadDays",
    "autoDraft",
    "managerDecides",
    "salaryTemplate",
    "timeZone",
    "targetReminders",
    "targetRemindBefore",
    "targetRemindAfter",
    "country",
    "hoursPerDay",
    "runFromDay",
    "staffPolicies",
    "name",
];

fn whole_in(
    c: &mut crate::rules::input::Check,
    v: &Map<String, Value>,
    key: &str,
    min: f64,
    max: f64,
    message: &str,
) {
    if let Some(x) = v.get(key).filter(|x| !x.is_null()) {
        match x.as_f64() {
            Some(x) if x.fract() == 0.0 && (min..=max).contains(&x) => {}
            _ => c.fail(key, message),
        }
    }
}

pub async fn put_settings(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<SettingsBody>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    let records = &st.records;
    let current = store::settings(records, &org, &actor).await?;
    let mut patch: Map<String, Value> = body
        .values
        .into_iter()
        .filter(|(k, _)| KEYS.contains(&k.as_str()))
        .collect();
    patch.remove("name");
    let mut c = crate::rules::input::Check::default();
    whole_in(&mut c, &patch, "codeDigits", 2.0, 8.0, "Use 2 to 8 digits");
    whole_in(&mut c, &patch, "nextCode", 1.0, 1e9, "Start from 1 or more");
    whole_in(
        &mut c,
        &patch,
        "defaultNoticeDays",
        0.0,
        365.0,
        "Notice period is 0 to 365 days",
    );
    whole_in(
        &mut c,
        &patch,
        "probationMonths",
        0.0,
        24.0,
        "Probation is 0 to 24 months",
    );
    whole_in(
        &mut c,
        &patch,
        "backdateDays",
        0.0,
        90.0,
        "At most 90 days back",
    );
    whole_in(
        &mut c,
        &patch,
        "trackingStartYear",
        2000.0,
        2100.0,
        "Choose a year",
    );
    whole_in(
        &mut c,
        &patch,
        "payDay",
        1.0,
        31.0,
        "Choose a day from 1 to 31",
    );
    whole_in(
        &mut c,
        &patch,
        "draftLeadDays",
        0.0,
        28.0,
        "Draft 0 to 28 days ahead",
    );
    if let Some(h) = patch.get("hoursPerDay").filter(|h| !h.is_null())
        && !h.as_f64().is_some_and(|h| (0.25..=24.0).contains(&h))
    {
        c.fail("hoursPerDay", "Use 0.25 to 24 hours");
    }
    whole_in(
        &mut c,
        &patch,
        "runFromDay",
        1.0,
        31.0,
        "Choose a day from 1 to 31",
    );
    for key in ["targetRemindBefore", "targetRemindAfter"] {
        whole_in(&mut c, &patch, key, 0.0, 28.0, "Choose 0 to 28 days");
    }
    if let Some(zone) = patch.get("timeZone").and_then(Value::as_str) {
        let zone = zone.trim().to_owned();
        if !zone.is_empty() && !store::is_zone(records, &org, &zone).await {
            c.fail("timeZone", "Use a time zone such as Asia/Kolkata");
        }
        patch.insert("timeZone".into(), json!(zone));
    }
    if patch
        .get("weeklyOffDays")
        .and_then(Value::as_array)
        .is_some_and(|a| a.len() > 6)
    {
        c.fail(
            "weeklyOffDays",
            "At least one day of the week must be a working day",
        );
    }
    if let Some(t) = patch
        .get("salaryTemplate")
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty())
    {
        match serde_json::from_str::<Vec<TemplateLine>>(t) {
            Ok(lines) => {
                if let Some(problem) = template_problem(&lines) {
                    c.fail("salaryTemplate", problem);
                }
            }
            Err(_) => c.fail("salaryTemplate", "The salary template could not be read"),
        }
    }
    for (key, longest) in [("payslipAddress", 400), ("payslipContact", 160)] {
        let said = patch.get(key).and_then(Value::as_str).unwrap_or_default();
        if said.chars().count() > longest {
            c.fail(key, format!("Keep it under {longest} characters"));
        } else if let Some(letter) = unprintable(said) {
            c.fail(key, format!("A payslip cannot print “{letter}” yet"));
        }
    }
    if let Some(p) = patch.get("codePrefix").and_then(Value::as_str) {
        patch.insert("codePrefix".into(), json!(p.trim().to_uppercase()));
    }
    c.done()?;
    let usual = |r: &RecordView| ["country", "hoursPerDay"].map(|k| r.values.get(k).cloned());
    let before = usual(&current);
    let saved = save(records, &org, "settings", &current, patch, &actor).await?;
    if usual(&saved) != before {
        crate::details::usual_changed(records, &org, &actor).await?;
    }
    Ok(Json(json!({ "settings": saved })))
}
