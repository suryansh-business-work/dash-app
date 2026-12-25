//! HR analytics: who joined and left, leave taken and how quickly it is decided, against the same number of days
//! before, with the make-up of the team. Counts and days only, never an amount.

use super::desk_user;
use crate::store::{self, LeaveData, Settings, leave_data, opt, s};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use portal_engine::calendar::{add_days, calendar_days, last_day_of, round_days, shift_month};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub const PERIODS: [i64; 4] = [30, 90, 180, 365];

#[derive(Deserialize)]
pub struct PeriodQuery {
    pub days: Option<i64>,
}

pub async fn analytics(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
) -> ApiResult<Json<Value>> {
    let actor = desk_user(&st, &headers, &org).await?;
    read(&st.records, &org, &actor, q.days).await.map(Json)
}

pub async fn read(
    records: &Records,
    org: &str,
    actor: &Actor,
    days: Option<i64>,
) -> ApiResult<Value> {
    let days = days.unwrap_or(90);
    if !PERIODS.contains(&days) {
        return Err(ApiError::bad_request(
            "The period is 30, 90, 180 or 365 days.",
        ));
    }
    let none = Map::new();
    let settings = Settings::from(&store::settings(records, org, actor).await?);
    let facts = Facts {
        people: records.all(org, "employees", &none).await?,
        leave: records.all(org, "leave", &none).await?,
        bank: records.all(org, "bank-requests", &none).await?,
        data: leave_data(records, org).await?,
        settings,
        today: store::today(records, org).await,
    };
    Ok(facts.answer(days))
}

struct Facts {
    people: Vec<RecordView>,
    leave: Vec<RecordView>,
    bank: Vec<RecordView>,
    data: LeaveData,
    settings: Settings,
    today: String,
}

/// Days from `from` to `to`, both counted.
struct Span {
    from: String,
    to: String,
}

impl Span {
    fn has(&self, day: &str) -> bool {
        self.from.as_str() <= day && day <= self.to.as_str()
    }
    /// Was the record made in it?
    fn made(&self, r: &RecordView) -> bool {
        r.created_at.get(..10).is_some_and(|d| self.has(d))
    }
}

#[allow(clippy::cast_precision_loss)]
fn share(part: usize, of: usize) -> Option<f64> {
    (of > 0).then_some(part as f64 / of as f64)
}

/// The average in tenths of a day.
#[allow(clippy::cast_precision_loss)]
fn average(days: &[i64]) -> Option<f64> {
    let sum = days.iter().sum::<i64>() as f64;
    (!days.is_empty()).then(|| (sum / days.len() as f64 * 10.0).round() / 10.0)
}

fn with_status<'a>(all: impl IntoIterator<Item = &'a RecordView>, status: &str) -> usize {
    all.into_iter()
        .filter(|r| s(&r.values, "status") == status)
        .count()
}

fn joined(p: &RecordView, span: &Span) -> bool {
    opt(&p.values, "joinDate").is_some_and(|d| span.has(d))
}

fn left(p: &RecordView, span: &Span) -> bool {
    s(&p.values, "status") == "exited" && opt(&p.values, "exitDate").is_some_and(|d| span.has(d))
}

/// Was this person employed on `day`? Their last working day is the last one that counts.
fn employed(p: &RecordView, day: &str) -> bool {
    let v = &p.values;
    let gone = match opt(v, "exitDate") {
        Some(last) => last < day,
        None => s(v, "status") == "exited",
    };
    !gone && opt(v, "joinDate").is_none_or(|d| d <= day)
}

/// How many of each, largest first.
fn counted<'a>(values: impl Iterator<Item = &'a str>) -> Vec<Value> {
    let mut sizes: BTreeMap<&str, usize> = BTreeMap::new();
    for v in values {
        *sizes.entry(v).or_default() += 1;
    }
    let mut rows: Vec<(&str, usize)> = sizes.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    rows.into_iter()
        .map(|(key, count)| json!({ "key": key, "count": count }))
        .collect()
}

/// `day` moved on by whole months, kept inside the month.
fn months_on(day: &str, months: i64) -> String {
    let month = shift_month(&day[..7], months);
    format!("{month}{}", &day[7..]).min(last_day_of(&month))
}

/// How long someone who joined on `join` has been here.
fn band(join: &str, today: &str) -> &'static str {
    let for_months = |months| months_on(join, months).as_str() <= today;
    if for_months(60) {
        "over-5-years"
    } else if for_months(24) {
        "2-to-5-years"
    } else if for_months(12) {
        "1-to-2-years"
    } else if for_months(6) {
        "6-to-12-months"
    } else {
        "under-6-months"
    }
}

impl Facts {
    /// Days of approved leave inside `span`, by type.
    fn leave_days(&self, span: &Span) -> BTreeMap<&str, f64> {
        let mut out: BTreeMap<&str, f64> = BTreeMap::new();
        for l in &self.leave {
            if s(&l.values, "status") != "approved" {
                continue;
            }
            for (day, part) in self.data.days_of(l, &self.settings) {
                if span.has(&day) {
                    *out.entry(s(&l.values, "leaveType")).or_default() += part;
                }
            }
        }
        out
    }

    fn days_off(&self, span: &Span) -> f64 {
        round_days(self.leave_days(span).values().sum())
    }

    fn headcount(&self, day: &str) -> usize {
        self.people.iter().filter(|p| employed(p, day)).count()
    }

    fn joiners(&self, span: &Span) -> usize {
        self.people.iter().filter(|p| joined(p, span)).count()
    }

    fn leavers(&self, span: &Span) -> usize {
        self.people.iter().filter(|p| left(p, span)).count()
    }

    /// The figures of one period.
    fn figures(&self, span: &Span) -> Value {
        let leavers = self.leavers(span);
        let start = self.headcount(&add_days(&span.from, -1));
        let end = self.headcount(&span.to);
        let asked: Vec<&RecordView> = self.leave.iter().filter(|l| span.made(l)).collect();
        let approved = with_status(asked.iter().copied(), "approved");
        let declined = with_status(asked.iter().copied(), "rejected");
        let waits: Vec<i64> = asked
            .iter()
            .filter(|l| matches!(s(&l.values, "status"), "approved" | "rejected"))
            .filter_map(|l| {
                let decided = opt(&l.values, "decidedAt")?.get(..10)?;
                Some(calendar_days(l.created_at.get(..10)?, decided) - 1)
            })
            .collect();
        json!({
            "headcount": end, "joiners": self.joiners(span), "leavers": leavers,
            // Leavers over the average of the people at the start and at the end.
            "attrition": share(2 * leavers, start + end),
            "leaveRequests": asked.len(), "leaveDays": self.days_off(span),
            "approvalRate": share(approved, approved + declined), "decisionDays": average(&waits),
            "bankRequests": self.bank.iter().filter(|b| span.made(b)).count(),
        })
    }

    /// The last twelve months up to today.
    fn months(&self) -> Vec<Value> {
        let day = &self.today;
        (0..12)
            .rev()
            .map(|back| {
                let month = shift_month(&day[..7], -back);
                let span = Span {
                    from: format!("{month}-01"),
                    to: last_day_of(&month).min(day.clone()),
                };
                json!({
                    "month": month, "joiners": self.joiners(&span), "leavers": self.leavers(&span),
                    "headcount": self.headcount(&span.to), "leaveDays": self.days_off(&span),
                })
            })
            .collect()
    }

    /// Departments with someone in them or who left in the period, largest first.
    fn departments(&self, now: &Span) -> Vec<Value> {
        let mut sums: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
        for p in &self.people {
            let row = [employed(p, &self.today), joined(p, now), left(p, now)];
            if row.contains(&true) {
                let sum = sums.entry(s(&p.values, "department").trim()).or_default();
                for (n, hit) in sum.iter_mut().zip(row) {
                    *n += usize::from(hit);
                }
            }
        }
        let mut rows: Vec<(&str, [usize; 3])> = sums.into_iter().collect();
        rows.sort_by_key(|(_, n)| std::cmp::Reverse(n[0]));
        rows.into_iter()
            .map(|(name, [headcount, joiners, leavers])| {
                json!({ "name": name, "headcount": headcount, "joiners": joiners, "leavers": leavers })
            })
            .collect()
    }

    fn answer(&self, days: i64) -> Value {
        let day = self.today.as_str();
        let now = Span {
            from: add_days(day, 1 - days),
            to: day.to_owned(),
        };
        let before = Span {
            from: add_days(&now.from, -days),
            to: add_days(&now.from, -1),
        };
        let here = || self.people.iter().filter(|p| employed(p, day));
        let statuses = |all: &[RecordView]| {
            counted(
                all.iter()
                    .filter(|r| now.made(r))
                    .map(|r| s(&r.values, "status")),
            )
        };
        let leave_days: Vec<Value> = self
            .leave_days(&now)
            .into_iter()
            .map(|(key, d)| json!({ "key": key, "days": round_days(d) }))
            .collect();
        let tenure = here()
            .filter_map(|p| opt(&p.values, "joinDate"))
            .map(|d| band(d, day));
        json!({
            "days": days, "from": now.from, "to": now.to, "previousFrom": before.from, "previousTo": before.to,
            "current": self.figures(&now), "previous": self.figures(&before),
            "waiting": {
                "onNotice": with_status(&self.people, "on-notice"),
                "leave": with_status(&self.leave, "pending"), "bank": with_status(&self.bank, "pending"),
            },
            "months": self.months(),
            "departments": self.departments(&now),
            "byType": counted(here().map(|p| s(&p.values, "employmentType"))),
            "byTenure": counted(tenure),
            "leaveByStatus": statuses(&self.leave),
            "leaveDaysByType": leave_days,
            "bankByStatus": statuses(&self.bank),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::record;

    fn person(dept: &str, join: &str, status: &str, exit: &Value) -> RecordView {
        record(
            "p",
            "2026-01-01T10:00:00Z",
            json!({ "department": dept, "joinDate": join, "status": status, "exitDate": exit, "employmentType": "full-time" }),
        )
    }

    fn leave(asked: &str, day: &str, status: &str, decided: &Value) -> RecordView {
        record(
            "l",
            &format!("{asked}T10:00:00Z"),
            json!({ "leaveType": "casual", "startDate": day, "endDate": day, "status": status, "decidedAt": decided }),
        )
    }

    fn facts() -> Facts {
        let none = Value::Null;
        Facts {
            people: vec![
                person("Sales", "2020-01-01", "active", &none),
                person("Sales", "2026-06-10", "active", &none),
                person("Design", "2025-03-31", "exited", &json!("2026-06-20")),
                person("Design", "2024-09-01", "on-notice", &json!("2026-07-15")),
                person("", "2026-08-01", "onboarding", &none),
            ],
            leave: vec![
                leave(
                    "2026-06-01",
                    "2026-06-03",
                    "approved",
                    &json!("2026-06-03T09:00:00Z"),
                ),
                leave(
                    "2026-06-05",
                    "2026-06-09",
                    "rejected",
                    &json!("2026-06-06T09:00:00Z"),
                ),
                leave("2026-06-28", "2026-07-20", "pending", &none),
                leave("2026-05-10", "2026-05-12", "approved", &none),
            ],
            bank: vec![record(
                "b",
                "2026-06-11T10:00:00Z",
                json!({ "status": "pending" }),
            )],
            data: LeaveData::default(),
            settings: Settings::from(&record("s", "", json!({}))),
            today: "2026-06-30".into(),
        }
    }

    #[test]
    fn compares_a_period_with_the_one_before() {
        let a = facts().answer(30);
        assert_eq!(a["from"], "2026-06-01");
        assert_eq!(a["to"], "2026-06-30");
        assert_eq!(a["previousFrom"], "2026-05-02");
        assert_eq!(a["previousTo"], "2026-05-31");
        let now = &a["current"];
        assert_eq!(
            *now,
            json!({
                "headcount": 3, "joiners": 1, "leavers": 1, "attrition": 2.0 / 6.0, "leaveRequests": 3, "leaveDays": 1.0,
                // Two days and one day.
                "approvalRate": 0.5, "decisionDays": 1.5, "bankRequests": 1,
            })
        );
        let before = &a["previous"];
        assert_eq!(before["headcount"], 3);
        assert_eq!(before["approvalRate"], 1.0);
        assert!(before["decisionDays"].is_null());
        assert_eq!(
            a["waiting"],
            json!({ "onNotice": 1, "leave": 1, "bank": 1 })
        );
    }

    #[test]
    fn shows_the_make_up_and_the_last_twelve_months() {
        let a = facts().answer(30);
        let months = a["months"].as_array().unwrap();
        assert_eq!(months.len(), 12);
        assert_eq!(months[0]["month"], "2025-07");
        assert_eq!(
            months[11],
            json!({ "month": "2026-06", "joiners": 1, "leavers": 1, "headcount": 3, "leaveDays": 1.0 })
        );
        assert_eq!(
            a["departments"],
            json!([
                { "name": "Sales", "headcount": 2, "joiners": 1, "leavers": 0 },
                { "name": "Design", "headcount": 1, "joiners": 0, "leavers": 1 },
            ])
        );
        assert_eq!(a["byType"], json!([{ "key": "full-time", "count": 3 }]));
        assert_eq!(a["byTenure"].as_array().unwrap().len(), 3);
        assert_eq!(
            a["leaveDaysByType"],
            json!([{ "key": "casual", "days": 1.0 }])
        );
        assert_eq!(a["leaveByStatus"].as_array().unwrap().len(), 3);
        assert_eq!(a["bankByStatus"], json!([{ "key": "pending", "count": 1 }]));
    }

    #[test]
    fn bands_tenure_by_whole_months() {
        let on = |join| band(join, "2026-06-30");
        assert_eq!(on("2026-06-30"), "under-6-months");
        assert_eq!(on("2026-01-01"), "under-6-months");
        assert_eq!(
            on("2025-12-31"),
            "6-to-12-months",
            "June has no 31st, so its last day counts"
        );
        assert_eq!(on("2025-06-30"), "1-to-2-years");
        assert_eq!(on("2022-01-01"), "2-to-5-years");
        assert_eq!(on("2021-06-30"), "over-5-years");
        assert_eq!(on("2026-08-01"), "under-6-months", "not started yet");
    }
}
