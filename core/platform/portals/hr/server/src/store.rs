//! Reading and writing HR records through the engine's `Records`: settings, history entries, saves that respect
//! versions, and the leave data balances are worked out from.

use crate::details;
use crate::rules::leave::{
    Accrual, Booked, GrantRule, Ledger, available_of, closing_of, leave_year_of, leave_year_range,
};
use crate::rules::payroll::{PayTiming, Schedule};
use crate::rules::place::{Holiday, Place};
use crate::rules::{self, now};
use crate::setup::{self, Item, LEAVE_TERMS};
use axum::http::StatusCode;
use mongodb::Collection;
use mongodb::bson::{Bson, Document, doc};
use mongodb::error::{Error, ErrorKind, WriteFailure};
use portal_engine::calendar::{weekday_numbers, working_days};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

/// A text value ("" when absent).
pub fn s<'a>(v: &'a Map<String, Value>, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}
/// A text value, None when absent or blank.
pub fn opt<'a>(v: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty())
}
pub fn n(v: &Map<String, Value>, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64)
}
pub fn b(v: &Map<String, Value>, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

pub fn conflict(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, message)
}

/// Did a unique index refuse this?
pub fn duplicate(e: &Error) -> bool {
    matches!(&*e.kind, ErrorKind::Write(WriteFailure::WriteError(w)) if w.code == 11000)
}

/// Tells the other portals about something that is no module of its own.
pub async fn tell(
    records: &Records,
    org: &str,
    kind: &str,
    data: Value,
    actor: &Actor,
) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let ev = Envelope::new(kind, "hr", org, &actor.email, actor.hops, data);
    records
        .db
        .collection::<Document>(OUTBOX)
        .insert_one(ev.outbox_doc())
        .await?;
    records.outbox_ready.notify_one();
    Ok(())
}

pub fn changed_under_you() -> ApiError {
    conflict("This record was changed a moment ago. Reload it and try again.")
}

/// Saves a whole document of an own collection against the version it was read at; version 0 was never saved.
pub async fn put_versioned<T: Serialize + Send + Sync>(
    store: Collection<T>,
    (id, read): (&str, i64),
    it: &T,
) -> ApiResult<()> {
    let find = doc! { "_id": id, "version": read };
    let done = store.replace_one(find, it).upsert(read == 0).await;
    match done {
        Ok(r) if r.matched_count == 1 || r.upserted_id.is_some() => Ok(()),
        Err(e) if !duplicate(&e) => Err(e.into()),
        _ => Err(changed_under_you()),
    }
}

/// `patch` over the record's values, saved against the version read.
pub async fn save(
    records: &Records,
    org: &str,
    module: &str,
    rec: &RecordView,
    patch: Map<String, Value>,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let mut values = rec.values.clone();
    values.extend(patch);
    match records
        .update(org, module, &rec.id, &values, rec.version, actor)
        .await?
    {
        Outcome::Done(v) => Ok(v),
        Outcome::Conflict(_) => Err(changed_under_you()),
        Outcome::NotFound => Err(ApiError::not_found("That record no longer exists.")),
    }
}

/// A live record of `module`, or 404 with `missing`.
pub async fn live(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    missing: &str,
) -> ApiResult<RecordView> {
    records
        .get(org, module, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found(missing))
}

pub async fn employee(records: &Records, org: &str, id: &str) -> ApiResult<RecordView> {
    live(records, org, "employees", id, "No such employee.").await
}

pub async fn remove(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    actor: &Actor,
) -> ApiResult<()> {
    records
        .set_deleted(org, module, id, true, None, actor)
        .await?;
    Ok(())
}

/// One change of an employee's record, field by field: `(field, label, from, to)`.
pub type Change = (&'static str, &'static str, Value, Value);

/// The fields of `patch` that differ from `before`, as history details.
pub fn changes(
    before: &Map<String, Value>,
    patch: &Map<String, Value>,
    labels: &[(&'static str, &'static str)],
) -> Vec<Change> {
    labels
        .iter()
        .filter_map(|(k, label)| {
            let to = patch.get(*k)?;
            let from = before.get(*k).cloned().unwrap_or(Value::Null);
            (from != *to).then(|| (*k, *label, from, to.clone()))
        })
        .collect()
}

/// One `employee-history` entry, before it is written.
pub struct Entry<'a> {
    pub kind: &'a str,
    pub summary: &'a str,
    pub effective: Option<&'a str>,
    pub reason: Option<&'a str>,
    pub note: Option<String>,
}

/// Writes an `employee-history` entry without a note.
#[allow(clippy::too_many_arguments)]
pub async fn history(
    records: &Records,
    org: &str,
    employee_id: &str,
    kind: &str,
    summary: &str,
    effective: Option<&str>,
    reason: Option<&str>,
    details: &[Change],
    actor: &Actor,
) -> ApiResult<RecordView> {
    let entry = Entry {
        kind,
        summary,
        effective,
        reason,
        note: None,
    };
    entry.write(records, org, employee_id, details, actor).await
}

impl Entry<'_> {
    pub async fn write(
        self,
        records: &Records,
        org: &str,
        employee_id: &str,
        details: &[Change],
        actor: &Actor,
    ) -> ApiResult<RecordView> {
        let details: Vec<Value> = details
        .iter()
        .map(|(field, label, from, to)| json!({ "field": field, "label": label, "from": from, "to": to }))
        .collect();
        let mut v = Map::new();
        v.insert("summary".into(), json!(self.summary));
        v.insert("employee".into(), json!(employee_id));
        v.insert("kind".into(), json!(self.kind));
        v.insert("note".into(), self.note.map_or(Value::Null, Value::String));
        v.insert(
            "effectiveDate".into(),
            self.effective.map_or(Value::Null, |d| json!(d)),
        );
        v.insert(
            "reason".into(),
            self.reason.map_or(Value::Null, |r| {
                json!(r.chars().take(200).collect::<String>())
            }),
        );
        v.insert(
            "details".into(),
            if details.is_empty() {
                Value::Null
            } else {
                json!(Value::Array(details).to_string())
            },
        );
        records
            .create(org, "employee-history", &v, None, actor)
            .await
    }
}

/// The HR settings an organization works by.
#[derive(Debug, Clone)]
pub struct Settings {
    pub code_prefix: String,
    pub code_digits: i64,
    pub next_code: i64,
    pub notice_days: i64,
    pub probation_months: i64,
    pub weekly_offs: Vec<u32>,
    pub start_month: u32,
    pub tracking_start_year: Option<i64>,
    pub schedule: Schedule,
    /// The day of a month from which its payroll can be prepared; None: any time, at most one month ahead.
    pub run_from_day: Option<u32>,
    /// A manager's answer settles a leave request (checked like HR's own).
    pub manager_decides: bool,
}

#[allow(clippy::cast_possible_truncation)]
fn int(v: &Map<String, Value>, k: &str, default: i64) -> i64 {
    n(v, k).map_or(default, |x| x as i64)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
impl Settings {
    pub fn from(rec: &RecordView) -> Self {
        let v = &rec.values;
        let offs: Vec<String> = v
            .get("weeklyOffDays")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            code_prefix: opt(v, "codePrefix").unwrap_or("EMP").to_owned(),
            code_digits: int(v, "codeDigits", 4).clamp(2, 8),
            next_code: int(v, "nextCode", 1).max(1),
            notice_days: int(v, "defaultNoticeDays", 30),
            probation_months: int(v, "probationMonths", 6),
            weekly_offs: weekday_numbers(&offs),
            start_month: s(v, "leaveYearStartMonth")
                .parse()
                .unwrap_or(1)
                .clamp(1, 12),
            tracking_start_year: n(v, "trackingStartYear").map(|y| y as i64),
            schedule: Schedule {
                timing: if s(v, "payTiming") == "next-month" {
                    PayTiming::NextMonth
                } else {
                    PayTiming::SameMonth
                },
                pay_day: u32::try_from(int(v, "payDay", 30).clamp(1, 31)).unwrap_or(30),
                draft_lead_days: int(v, "draftLeadDays", 5).clamp(0, 28),
            },
            run_from_day: n(v, "runFromDay").map(|d| d.clamp(1.0, 31.0) as u32),
            manager_decides: b(v, "managerDecides"),
        }
    }
}

/// The organization's settings record, made with defaults the first time it is asked for.
pub async fn settings(records: &Records, org: &str, actor: &Actor) -> ApiResult<RecordView> {
    if let Some(r) = records
        .all(org, "settings", &Map::new())
        .await?
        .into_iter()
        .next()
    {
        return Ok(r);
    }
    let year: i64 = rules::today()[..4].parse().unwrap_or(2026);
    let mut v = Map::new();
    v.insert("name".into(), json!("default"));
    v.insert("weeklyOffDays".into(), json!(["sat", "sun"]));
    v.insert("trackingStartYear".into(), json!(year));
    match records.create(org, "settings", &v, None, actor).await {
        Ok(r) => Ok(r),
        // Made by another request a moment ago (the name is unique).
        Err(e) if e.status == StatusCode::UNPROCESSABLE_ENTITY => records
            .all(org, "settings", &Map::new())
            .await?
            .into_iter()
            .next()
            .ok_or(e),
        Err(e) => Err(e),
    }
}

/// The day it is in `zone` (a value or an expression over the settings document), read by the database, which knows
/// the world's time zones. None without a settings document, or when the zone is not one.
async fn day_in(records: &Records, org: &str, zone: Bson) -> Option<String> {
    let day = doc! { "$dateToString": { "date": "$$NOW", "format": "%Y-%m-%d", "timezone": zone } };
    let mut rows = records
        .coll("settings")
        .aggregate([
            doc! { "$match": { "orgId": org, "deletedAt": Bson::Null } },
            doc! { "$limit": 1 },
            doc! { "$project": { "_id": 0, "day": day } },
        ])
        .await
        .ok()?;
    if !rows.advance().await.ok()? {
        return None;
    }
    let row: Document = rows.deserialize_current().ok()?;
    row.get_str("day").ok().map(str::to_owned)
}

/// Today's day key where the organization is: the time zone of HR's settings, else the one of Admin's app settings.
pub async fn today(records: &Records, org: &str) -> String {
    let set = doc! { "$gt": ["$values.timeZone", ""] };
    let zone = doc! { "$cond": [set, "$values.timeZone", Bson::Null] };
    match day_in(records, org, zone.into()).await {
        Some(day) => day,
        None => records.today(org).await,
    }
}

/// Is `zone` a time zone the database can work with? (The settings document exists by now.)
pub async fn is_zone(records: &Records, org: &str, zone: &str) -> bool {
    !zone.starts_with('$') && day_in(records, org, zone.into()).await.is_some()
}

/// Admin's app settings: HR's day follows the time zone of the organization. A zone set here stays until Admin
/// changes its own.
pub async fn admin_settings(records: &Records, ev: &Envelope, actor: &Actor) -> ApiResult<()> {
    let zone = ev.data.pointer("/values/timeZone").and_then(Value::as_str);
    let Some(zone) = zone.map(str::trim).filter(|z| !z.is_empty()) else {
        return Ok(());
    };
    let current = settings(records, &ev.org_id, actor).await?;
    let changed = ev.data.get("changed").and_then(Value::as_array);
    let chosen = changed.is_some_and(|c| c.iter().any(|k| k == "timeZone"));
    let own = opt(&current.values, "timeZone");
    if own == Some(zone) || (own.is_some() && !chosen) || !is_zone(records, &ev.org_id, zone).await
    {
        return Ok(());
    }
    let mut patch = Map::new();
    patch.insert("timeZone".into(), json!(zone));
    save(records, &ev.org_id, "settings", &current, patch, actor).await?;
    Ok(())
}

/// Someone's own week and the place they work at.
#[derive(Default)]
struct OwnDays {
    offs: Option<Vec<u32>>,
    place: Place,
}

/// Everything leave balances and unpaid days are worked out from, loaded once per request.
#[derive(Default)]
pub struct LeaveData {
    pub types: Vec<RecordView>,
    pub holidays: Vec<Holiday>,
    /// Pending and approved requests.
    pub leave: Vec<RecordView>,
    pub adjustments: Vec<RecordView>,
    /// By work email, in lower case.
    people: HashMap<String, OwnDays>,
    /// Where everyone else works.
    home: Place,
    /// Leave terms by country.
    terms: Vec<Item>,
}

pub async fn leave_data(records: &Records, org: &str) -> ApiResult<LeaveData> {
    let none = Map::new();
    let mut leave = records.all(org, "leave", &none).await?;
    leave.retain(|r| matches!(s(&r.values, "status"), "pending" | "approved"));
    let settings = records.all(org, "settings", &none).await?;
    let home = settings.first().map_or("", |r| s(&r.values, "country"));
    let mut people = HashMap::new();
    let known = details::all(records, org).await?;
    if !known.is_empty() {
        let emails: HashMap<String, String> = records
            .all(org, "employees", &none)
            .await?
            .into_iter()
            .map(|e| (s(&e.values, "email").to_lowercase(), e.id))
            .map(|(email, id)| (id, email))
            .collect();
        for d in known {
            if let Some(email) = emails.get(&d.id) {
                let own = OwnDays {
                    offs: d.offs(),
                    place: d.place(home),
                };
                people.insert(email.clone(), own);
            }
        }
    }
    let mut terms = setup::all(records, org).await?;
    terms.retain(|t| t.kind == LEAVE_TERMS && t.active);
    Ok(LeaveData {
        people,
        terms,
        home: Place {
            country: home.to_owned(),
            ..Place::default()
        },
        types: records.all(org, "leave-types", &none).await?,
        holidays: records
            .all(org, "holidays", &none)
            .await?
            .iter()
            .map(|h| Holiday::from(&h.values))
            .collect(),
        leave,
        adjustments: records.all(org, "leave-adjustments", &none).await?,
    })
}

impl LeaveData {
    /// The weekdays someone does not work, and the holidays kept where they work.
    pub fn days_off(&self, email: &str, settings: &Settings) -> (Vec<u32>, Vec<String>) {
        let own = self.people.get(&email.to_lowercase());
        let offs = own.and_then(|o| o.offs.clone());
        let place = own.map_or(&self.home, |o| &o.place);
        let kept = self.holidays.iter().filter(|h| h.kept_at(place));
        (
            offs.unwrap_or_else(|| settings.weekly_offs.clone()),
            kept.map(|h| h.date.clone()).collect(),
        )
    }

    /// The country someone works in.
    pub fn country_of(&self, email: &str) -> &str {
        let own = self.people.get(&email.to_lowercase());
        &own.map_or(&self.home, |o| &o.place).country
    }

    /// What the person's country changes about a leave type.
    fn terms_for(&self, email: &str, code: &str) -> Option<&Item> {
        let country = self.country_of(email);
        self.terms
            .iter()
            .find(|t| t.text("country") == country && t.text("leaveType") == code)
    }

    /// The dates a request takes and how much of each (weekly offs and holidays cost nothing).
    pub fn days_of(&self, leave: &RecordView, settings: &Settings) -> Vec<(String, f64)> {
        let v = &leave.values;
        let (offs, holidays) = self.days_off(s(v, "employee"), settings);
        working_days(
            s(v, "startDate"),
            s(v, "endDate"),
            opt(v, "halfDay").is_some(),
            &offs,
            &holidays,
        )
    }

    /// Is leave of this code paid? (A code with no leave type: only "unpaid" is unpaid.)
    pub fn paid(&self, code: &str) -> bool {
        self.types
            .iter()
            .find(|t| s(&t.values, "code") == code)
            .map_or(code != "unpaid", |t| {
                t.values
                    .get("paid")
                    .and_then(Value::as_bool)
                    .unwrap_or(true)
            })
    }

    /// `LeaveBalances` of one employee for a leave year (the current one when None).
    pub fn balances(
        &self,
        employee: &RecordView,
        settings: &Settings,
        year: Option<i64>,
        today: &str,
    ) -> Value {
        let target = year.unwrap_or_else(|| leave_year_of(today, settings.start_month));
        let (from, to) = leave_year_range(target, settings.start_month);
        let as_of = if today < to.as_str() {
            today.to_owned()
        } else {
            to.clone()
        };
        let email = s(&employee.values, "email");
        let ledger = Ledger {
            start_month: settings.start_month,
            tracking_start_year: settings.tracking_start_year.unwrap_or(target).min(target),
            joining: opt(&employee.values, "joinDate")
                .unwrap_or("1970-01-01")
                .to_owned(),
            requests: self
                .leave
                .iter()
                .filter(|l| s(&l.values, "employee").eq_ignore_ascii_case(email))
                .map(|l| Booked {
                    code: s(&l.values, "leaveType").to_owned(),
                    approved: s(&l.values, "status") == "approved",
                    days: self.days_of(l, settings),
                })
                .collect(),
            adjustments: self
                .adjustments
                .iter()
                .filter(|a| s(&a.values, "employee") == employee.id)
                .map(|a| {
                    #[allow(clippy::cast_possible_truncation)]
                    let y = n(&a.values, "leaveYear").unwrap_or(0.0) as i64;
                    (
                        s(&a.values, "leaveType").to_owned(),
                        y,
                        n(&a.values, "days").unwrap_or(0.0),
                    )
                })
                .collect(),
        };
        let balances: Vec<Value> = self
            .types
            .iter()
            .filter(|t| t.values.get("active").and_then(Value::as_bool).unwrap_or(true))
            .filter_map(|t| {
                let v = &t.values;
                let code = s(v, "code");
                let here = self.terms_for(email, code).map(|x| &x.values);
                if here.is_some_and(|h| h.get("offered") == Some(&Value::Bool(false))) {
                    return None;
                }
                let term = |key: &str| here.and_then(|h| n(h, key)).or_else(|| n(v, key)).unwrap_or(0.0);
                let rule = GrantRule {
                    annual_quota: term("annualQuota"),
                    accrual: if s(v, "accrual") == "monthly" { Accrual::Monthly } else { Accrual::Yearly },
                };
                let f = ledger.figures_for(code, &rule, term("carryForwardMax"), target, &as_of);
                let paid = v.get("paid").and_then(Value::as_bool).unwrap_or(true);
                Some(json!({
                    "code": code, "name": s(v, "name"), "paid": paid,
                    "granted": f.granted, "carried": f.carried, "adjusted": f.adjusted, "taken": f.taken, "pending": f.pending,
                    "available": if paid { json!(available_of(&f)) } else { Value::Null },
                    "closing": closing_of(&f),
                }))
            })
            .collect();
        json!({ "year": target, "from": from, "to": to, "balances": balances })
    }
}

/// Works out the employee's current balances and keeps them on the record (and so on the Employee portal).
pub async fn refresh_balances(
    records: &Records,
    org: &str,
    employee_id: &str,
    actor: &Actor,
) -> ApiResult<Value> {
    let rec = employee(records, org, employee_id).await?;
    let settings = Settings::from(&settings(records, org, actor).await?);
    let data = leave_data(records, org).await?;
    let balances = data.balances(&rec, &settings, None, &today(records, org).await);
    let text = balances.to_string();
    if s(&rec.values, "leaveBalances") != text {
        let mut patch = Map::new();
        patch.insert("leaveBalances".into(), json!(text));
        // A save that lost a race is redone by the next change; balances are always worked out afresh.
        if let Err(e) = save(records, org, "employees", &rec, patch, actor).await {
            tracing::warn!(error = %e.message, "leave balances not saved");
        }
    }
    Ok(balances)
}

/// The employee whose work email is `email`.
pub async fn employee_by_email(
    records: &Records,
    org: &str,
    email: &str,
) -> ApiResult<Option<RecordView>> {
    let mut m = Map::new();
    m.insert("email".into(), json!(email.trim().to_lowercase()));
    let mut found = records.all(org, "employees", &m).await?;
    if found.is_empty() && email.trim() != email.trim().to_lowercase() {
        m.insert("email".into(), json!(email.trim()));
        found = records.all(org, "employees", &m).await?;
    }
    Ok(found.into_iter().next())
}

/// Closes the notice of everyone whose last working day has passed: status exited, and a history entry.
pub async fn sweep_exits(records: &Records, org: &str, actor: &Actor) -> ApiResult<usize> {
    let mut m = Map::new();
    m.insert("status".into(), json!("on-notice"));
    let day = today(records, org).await;
    let mut closed = 0;
    for rec in records.all(org, "employees", &m).await? {
        let Some(last) = opt(&rec.values, "exitDate") else {
            continue;
        };
        if last >= day.as_str() {
            continue;
        }
        let mut patch = Map::new();
        patch.insert("status".into(), json!("exited"));
        if save(records, org, "employees", &rec, patch, actor)
            .await
            .is_ok()
        {
            history(
                records,
                org,
                &rec.id,
                "exited",
                "Left the organization",
                Some(last),
                None,
                &[],
                actor,
            )
            .await?;
            closed += 1;
        }
    }
    Ok(closed)
}

/// Pay revisions from before they named their employee's email: named now, so that the Employee portal hears of them.
pub async fn name_structures(records: &Records, org: &str, actor: &Actor) -> ApiResult<()> {
    let all = records.all(org, "compensation", &Map::new()).await?;
    for rec in all {
        if opt(&rec.values, "employeeEmail").is_some() {
            continue;
        }
        let emp = records
            .get(org, "employees", s(&rec.values, "employee"))
            .await?;
        let Some(email) = emp.as_ref().and_then(|e| opt(&e.values, "email")) else {
            continue;
        };
        let mut patch = Map::new();
        patch.insert("employeeEmail".into(), json!(email));
        save(records, org, "compensation", &rec, patch, actor).await?;
    }
    Ok(())
}

/// Appends an entry to a JSON list kept in a longtext value.
pub fn push_json(current: Option<&Value>, item: Value) -> Value {
    let mut list: Vec<Value> = current
        .and_then(Value::as_str)
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default();
    list.push(item);
    json!(Value::Array(list).to_string())
}

/// A record as the store would answer it, for unit tests.
#[cfg(test)]
pub fn record(id: &str, created_at: &str, values: Value) -> RecordView {
    let Value::Object(values) = values else {
        panic!("values are an object");
    };
    RecordView {
        id: id.into(),
        values,
        created_at: created_at.into(),
        updated_at: created_at.into(),
        created_by: String::new(),
        updated_by: String::new(),
        version: 1,
        deleted_at: None,
        source: None,
        refs: Map::new(),
    }
}

/// A run's history entry.
pub fn event(by: &str, action: &str, note: Option<&str>) -> Value {
    let mut e = json!({ "at": now(), "by": by, "action": action });
    if let Some(n) = note {
        e["note"] = json!(n);
    }
    e
}
