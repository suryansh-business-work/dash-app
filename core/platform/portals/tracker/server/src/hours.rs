//! Hours: what the intervals of a day add up to, what was expected of the person that day, and how the two compare.
//! Idle time never counts; approved time away from the computer does.

use crate::breaks::{self, Breaks};
use crate::people::{self, Grant};
use crate::settings::{self, Settings, WEEK};
use crate::store::{
    DAY, DAYS, INTERVALS, MINUTE, all, bson, coll, flag, int, key, now, opt_int, text,
};
use crate::workplaces::{self, Holiday, Workplace};
use crate::zone;
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::calendar;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, Records};
use portal_engine::values::{civil_from_days, is_date};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

/// The longest range a page or the app may ask for.
pub const MOST_DAYS: usize = 93;
const APPS: i64 = 30;

/// Why a day has no target, or only half of one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Off {
    pub kind: &'static str,
    pub name: String,
}

/// Holidays and approved leave of some days.
#[derive(Debug, Default)]
pub struct DaysOff {
    holidays: HashMap<String, Vec<Holiday>>,
    /// Where HR says people work, by email.
    places: HashMap<String, Workplace>,
    /// `(email, from, to, half)`
    leave: Vec<(String, String, String, bool)>,
}

impl DaysOff {
    pub async fn load(records: &Records, org: &str, from: &str, to: &str) -> ApiResult<Self> {
        let live = || doc! { "orgId": org, "deletedAt": Bson::Null };
        let value = |d: &Document, k: &str| {
            d.get_document("values")
                .map(|v| text(v, k))
                .unwrap_or_default()
        };
        let mut holidays = live();
        holidays.extend(doc! {
            "values.date": { "$gte": from, "$lte": to }, "values.optional": { "$ne": true }, "values.cancelled": { "$ne": true },
        });
        let holidays: Vec<Document> = records
            .coll("days-off")
            .find(holidays)
            .await?
            .try_collect()
            .await?;
        let mut leave = live();
        leave.extend(doc! {
            "values.status": "approved", "values.startDate": { "$lte": to }, "values.endDate": { "$gte": from },
        });
        let leave: Vec<Document> = records
            .coll("leave")
            .find(leave)
            .await?
            .try_collect()
            .await?;
        let mut kept: HashMap<String, Vec<Holiday>> = HashMap::new();
        for d in &holidays {
            let v = d.get_document("values").cloned().unwrap_or_default();
            let one = Holiday::of(&v);
            kept.entry(text(&v, "date")).or_default().push(one);
        }
        Ok(Self {
            holidays: kept,
            places: workplaces::all(records, org).await?,
            leave: leave
                .iter()
                .map(|d| {
                    (
                        value(d, "employee"),
                        value(d, "startDate"),
                        value(d, "endDate"),
                        !value(d, "halfDay").is_empty(),
                    )
                })
                .collect(),
        })
    }

    /// What is expected of somebody on a day, in milliseconds, and why it is less than usual.
    pub fn target(&self, g: &Grant, s: &Settings, day: &str) -> (i64, Option<Off>) {
        let usual = g.target_minutes(s) * MINUTE;
        let nowhere = Workplace::default();
        let place = self.places.get(&g.email).unwrap_or(&nowhere);
        let holiday = self.holidays.get(day).into_iter().flatten();
        if let Some(h) = holiday.into_iter().find(|h| h.keeps(place)) {
            return (
                0,
                Some(Off {
                    kind: "holiday",
                    name: h.name.clone(),
                }),
            );
        }
        let weekday = calendar::weekday(day).map_or("", |d| WEEK[d as usize]);
        if !g.works_on(s).iter().any(|d| d == weekday) {
            return (
                0,
                Some(Off {
                    kind: "weekly",
                    name: "Day off".into(),
                }),
            );
        }
        let covers = |(email, from, to, _): &&(String, String, String, bool)| {
            *email == g.email && from.as_str() <= day && day <= to.as_str()
        };
        match self.leave.iter().find(covers) {
            Some((.., true)) => (
                usual / 2,
                Some(Off {
                    kind: "leave",
                    name: "Half a day of leave".into(),
                }),
            ),
            Some(_) => (
                0,
                Some(Off {
                    kind: "leave",
                    name: "Leave".into(),
                }),
            ),
            None => (usual, None),
        }
    }
}

/// One person's day.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub day: String,
    pub status: &'static str,
    pub target_ms: i64,
    pub active_ms: i64,
    pub off_computer_ms: i64,
    pub worked_ms: i64,
    pub idle_ms: i64,
    /// Active time as a share of active and idle time.
    pub activity: Option<i64>,
    /// The name of a holiday or leave.
    pub name: Option<String>,
    /// How long they said they were on a break, in a meeting or away.
    pub breaks: Breaks,
}

pub fn activity(active: i64, idle: i64) -> Option<i64> {
    (active + idle > 0).then(|| (active * 100 + (active + idle) / 2) / (active + idle))
}

fn status(l: &Line, off: Option<&Off>, today: &str) -> &'static str {
    if let Some(off) = off.filter(|_| l.target_ms == 0) {
        return off.kind;
    }
    if l.day.as_str() > today {
        "future"
    } else if l.target_ms > 0 && l.worked_ms >= l.target_ms {
        "done"
    } else if l.day == today {
        "today"
    } else if l.worked_ms == 0 {
        "none"
    } else {
        "short"
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Total {
    pub target_ms: i64,
    pub active_ms: i64,
    pub off_computer_ms: i64,
    pub worked_ms: i64,
    pub idle_ms: i64,
    /// Short of the target, over the days that are done.
    pub missing_ms: i64,
    pub over_ms: i64,
    pub activity: Option<i64>,
    pub breaks: Breaks,
}

/// The sum of some days; what is still to come expects nothing yet.
pub fn total(lines: &[Line]) -> Total {
    let mut t = Total::default();
    for l in lines {
        if l.status != "future" {
            t.target_ms += l.target_ms;
            t.over_ms += (l.worked_ms - l.target_ms).max(0);
        }
        if !matches!(l.status, "future" | "today") {
            t.missing_ms += (l.target_ms - l.worked_ms).max(0);
        }
        t.active_ms += l.active_ms;
        t.off_computer_ms += l.off_computer_ms;
        t.worked_ms += l.worked_ms;
        t.idle_ms += l.idle_ms;
        t.breaks += l.breaks;
    }
    t.activity = activity(t.active_ms, t.idle_ms);
    t
}

/// Every day of a range, or why it cannot be one.
pub fn range(from: &str, to: &str) -> ApiResult<Vec<String>> {
    if !is_date(from) || !is_date(to) {
        return Err(ApiError::bad_request(
            "Use days like 2026-09-01 for from and to.",
        ));
    }
    if from > to {
        return Err(ApiError::bad_request(
            "The first day has to come before the last.",
        ));
    }
    let days = calendar::each_day(from, to);
    if days.len() > MOST_DAYS {
        return Err(ApiError::bad_request(format!(
            "Ask for at most {MOST_DAYS} days."
        )));
    }
    Ok(days)
}

/// Hours of some people over some days, with what they need to be compared.
pub struct Sheet {
    pub settings: Settings,
    pub days: Vec<String>,
    off: DaysOff,
    /// `email|day` to the stored sums of the intervals.
    sums: HashMap<String, Document>,
    /// `email|day` to approved time away from the computer.
    away: HashMap<String, i64>,
    breaks: HashMap<String, Breaks>,
    /// The time zones' days now.
    today: HashMap<String, String>,
}

impl Sheet {
    pub async fn load(
        records: &Records,
        org: &str,
        people: &[Grant],
        days: Vec<String>,
    ) -> ApiResult<Self> {
        let (settings, _) = settings::read(records, org).await?;
        let (from, to) = (
            days.first().cloned().unwrap_or_default(),
            days.last().cloned().unwrap_or_default(),
        );
        let emails: Vec<&str> = people.iter().map(|g| g.email.as_str()).collect();
        let sums =
            doc! { "org": org, "day": { "$gte": &from, "$lte": &to }, "email": { "$in": &emails } };
        let sums: Vec<Document> = coll(&records.db, DAYS)
            .find(sums)
            .await?
            .try_collect()
            .await?;
        let claims = doc! {
            "orgId": org, "deletedAt": Bson::Null, "values.status": "approved",
            "values.day": { "$gte": &from, "$lte": &to }, "values.employee": { "$in": &emails },
        };
        let claims: Vec<Document> = records
            .coll("claims")
            .find(claims)
            .await?
            .try_collect()
            .await?;
        let mut away = HashMap::new();
        for c in &claims {
            let v = c.get_document("values").cloned().unwrap_or_default();
            *away
                .entry(format!("{}|{}", text(&v, "employee"), text(&v, "day")))
                .or_insert(0) += int(&v, "minutes") * MINUTE;
        }
        let mut today = HashMap::new();
        for g in people {
            if !today.contains_key(&g.zone) {
                today.insert(
                    g.zone.clone(),
                    zone::local(&records.db, &g.zone, now()).await?.day,
                );
            }
        }
        Ok(Self {
            settings,
            off: DaysOff::load(records, org, &from, &to).await?,
            breaks: breaks::between(records, org, &emails, &from, &to).await?,
            days,
            sums: sums
                .into_iter()
                .map(|d| (format!("{}|{}", text(&d, "email"), text(&d, "day")), d))
                .collect(),
            away,
            today,
        })
    }

    pub fn today(&self, g: &Grant) -> &str {
        self.today.get(&g.zone).map_or("", String::as_str)
    }

    pub fn sum(&self, g: &Grant, day: &str) -> Option<&Document> {
        self.sums.get(&format!("{}|{day}", g.email))
    }

    pub fn line(&self, g: &Grant, day: &str) -> Line {
        let sum = self.sum(g, day);
        let of = |k: &str| sum.map_or(0, |d| int(d, k));
        let (mut target, mut off) = self.off.target(g, &self.settings, day);
        // Nobody is short of hours before they had access, or after it ended.
        let at = |k: &str| opt_int(&g.doc, k).map(|ms| civil_from_days(ms.div_euclid(DAY)));
        if at("invitedAt").is_some_and(|d| day < d.as_str())
            || (!g.active && at("endedAt").is_some_and(|d| day > d.as_str()))
        {
            (target, off) = (0, None);
        }
        let person_day = format!("{}|{day}", g.email);
        let away = self.away.get(&person_day).copied().unwrap_or(0);
        let (active, idle) = (of("activeMs"), of("idleMs"));
        let mut l = Line {
            day: day.to_owned(),
            status: "",
            target_ms: target,
            active_ms: active,
            off_computer_ms: away,
            worked_ms: active + away,
            idle_ms: idle,
            activity: activity(active, idle),
            name: off
                .as_ref()
                .filter(|o| o.kind != "weekly")
                .map(|o| o.name.clone()),
            breaks: self.breaks.get(&person_day).copied().unwrap_or_default(),
        };
        l.status = status(&l, off.as_ref(), self.today(g));
        l
    }

    pub fn lines(&self, g: &Grant) -> Vec<Line> {
        self.days.iter().map(|d| self.line(g, d)).collect()
    }

    /// Why today is free for somebody, for the app.
    pub fn day_off(&self, g: &Grant, day: &str) -> Option<Off> {
        self.off.target(g, &self.settings, day).1
    }
}

/// `days` and `total` of one person, as the app and their own page show them.
pub async fn of_person(
    records: &Records,
    org: &str,
    g: &Grant,
    from: &str,
    to: &str,
) -> ApiResult<Value> {
    let sheet = Sheet::load(records, org, std::slice::from_ref(g), range(from, to)?).await?;
    let lines = sheet.lines(g);
    Ok(json!({ "days": lines, "total": total(&lines), "today": sheet.today(g) }))
}

/// Adds up the intervals of one person's day again. A day whose intervals were deleted keeps its sums.
pub async fn rebuild(records: &Records, org: &str, email: &str, day: &str) -> ApiResult<()> {
    let db = &records.db;
    let id = key(org, email, day);
    let stored = coll(db, DAYS)
        .find_one(doc! { "_id": &id })
        .await?
        .unwrap_or_default();
    let mut set =
        doc! { "org": org, "email": email, "day": day, "stale": true, "changedAt": now() };
    if !flag(&stored, "detailsGone") {
        let of_day = doc! { "$match": { "org": org, "email": email, "day": day } };
        let sums = [
            of_day.clone(),
            doc! { "$group": {
                "_id": "$project", "name": { "$last": "$projectName" }, "active": { "$sum": "$activeMs" }, "idle": { "$sum": "$idleMs" },
                "keys": { "$sum": "$keys" }, "clicks": { "$sum": "$clicks" },
                "first": { "$min": "$startedAt" }, "last": { "$max": "$endedAt" },
            } },
            doc! { "$sort": { "active": -1, "_id": 1 } },
        ];
        let rows: Vec<Document> = coll(db, INTERVALS)
            .aggregate(sums)
            .await?
            .try_collect()
            .await?;
        let apps = [
            of_day,
            doc! { "$unwind": "$apps" },
            doc! { "$group": { "_id": "$apps.name", "ms": { "$sum": "$apps.ms" } } },
            doc! { "$sort": { "ms": -1, "_id": 1 } },
            doc! { "$limit": APPS },
            doc! { "$project": { "_id": 0, "name": "$_id", "ms": 1 } },
        ];
        let apps: Vec<Document> = coll(db, INTERVALS)
            .aggregate(apps)
            .await?
            .try_collect()
            .await?;
        let sum = |k: &str| rows.iter().map(|r| int(r, k)).sum::<i64>();
        let projects: Vec<Document> = rows
            .iter()
            .map(|r| doc! { "id": text(r, "_id"), "name": text(r, "name"), "activeMs": int(r, "active"), "idleMs": int(r, "idle") })
            .collect();
        set.extend(doc! {
            "projects": projects, "apps": apps, "activeMs": sum("active"), "idleMs": sum("idle"), "keys": sum("keys"), "clicks": sum("clicks"),
            "firstAt": rows.iter().map(|r| int(r, "first")).min().map_or(Bson::Null, Bson::Int64),
            "lastAt": rows.iter().map(|r| int(r, "last")).max().map_or(Bson::Null, Bson::Int64),
        });
    }
    coll(db, DAYS)
        .update_one(doc! { "_id": &id }, doc! { "$set": set })
        .upsert(true)
        .await?;
    Ok(())
}

/// Tells the other portals what changed: one record per person and day, without details.
pub async fn publish(records: &Records) -> ApiResult<usize> {
    let stale = all(
        &records.db,
        DAYS,
        doc! { "stale": true },
        doc! { "changedAt": 1 },
        2000,
    )
    .await?;
    for d in &stale {
        let (org, email, day) = (text(d, "org"), text(d, "email"), text(d, "day"));
        // Two uploads at once may have added up before both were stored.
        rebuild(records, &org, &email, &day).await?;
        let Some(g) = people::find(records, &org, &email).await? else {
            continue;
        };
        let sheet = Sheet::load(records, &org, std::slice::from_ref(&g), vec![day.clone()]).await?;
        tell(records, &org, &email, &sheet.line(&g, &day)).await?;
        let id = key(&org, &email, &day);
        coll(&records.db, DAYS)
            .update_one(doc! { "_id": id }, doc! { "$set": { "stale": false } })
            .await?;
    }
    Ok(stale.len())
}

async fn tell(records: &Records, org: &str, email: &str, l: &Line) -> ApiResult<()> {
    let minutes = |ms: i64| json!((ms + MINUTE / 2) / MINUTE);
    let values: Map<String, Value> = BTreeMap::from([
        ("employee", json!(email)),
        ("day", json!(l.day)),
        ("workedMinutes", minutes(l.worked_ms)),
        ("activeMinutes", minutes(l.active_ms)),
        ("offComputerMinutes", minutes(l.off_computer_ms)),
        ("idleMinutes", minutes(l.idle_ms)),
        ("targetMinutes", minutes(l.target_ms)),
    ])
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    let same: Map<String, Value> = ["employee", "day"]
        .iter()
        .map(|k| ((*k).to_owned(), values[*k].clone()))
        .collect();
    let actor = Actor::person(email);
    match records.all(org, "daily-totals", &same).await?.pop() {
        None => drop(
            records
                .create(org, "daily-totals", &values, None, &actor)
                .await?,
        ),
        Some(old)
            if values
                .iter()
                .any(|(k, v)| old.values.get(k).and_then(Value::as_f64) != v.as_f64()) =>
        {
            let saved = records
                .update(org, "daily-totals", &old.id, &values, old.version, &actor)
                .await?;
            if !matches!(saved, Outcome::Done(_)) {
                tracing::warn!(
                    org,
                    "a daily total changed meanwhile; the next round writes it"
                );
            }
        }
        Some(_) => {}
    }
    Ok(())
}

/// The first session of a day is the person's attendance, unless they marked it before; a later mark is written to it.
pub async fn attend(
    records: &Records,
    org: &str,
    email: &str,
    day: &str,
    at: i64,
    status: Option<&str>,
) -> ApiResult<()> {
    let at = mongodb::bson::DateTime::from_millis(at)
        .try_to_rfc3339_string()
        .unwrap_or_default();
    let same = json!({ "employee": email, "day": day });
    let same = same.as_object().cloned().unwrap_or_default();
    let actor = Actor::person(email);
    let there = records.all(org, "attendance", &same).await?;
    let there = there.into_iter().next();
    let mut values = there.as_ref().map_or(same, |old| old.values.clone());
    if let Some(status) = status {
        values.insert("status".into(), json!(status));
    }
    let Some(old) = there else {
        values.insert("at".into(), json!(at));
        let made = records.create(org, "attendance", &values, None, &actor);
        return match made.await {
            Err(e) if e.status.as_u16() != 422 => Err(e),
            _ => Ok(()), // refused: a second session at the same moment was faster
        };
    };
    if values != old.values {
        records
            .update(org, "attendance", &old.id, &values, old.version, &actor)
            .await?;
    }
    Ok(())
}

pub async fn present(records: &Records, org: &str, email: &str, day: &str) -> ApiResult<bool> {
    let filter =
        doc! { "orgId": org, "values.employee": email, "values.day": day, "deletedAt": Bson::Null };
    Ok(records.coll("attendance").count_documents(filter).await? > 0)
}

/// Today of one person, as the heartbeat and the sync answer it.
pub async fn today(records: &Records, org: &str, g: &Grant) -> ApiResult<Value> {
    let local = zone::local(&records.db, &g.zone, now()).await?;
    let sheet = Sheet::load(
        records,
        org,
        std::slice::from_ref(g),
        vec![local.day.clone()],
    )
    .await?;
    let l = sheet.line(g, &local.day);
    Ok(json!({
        "day": l.day, "endsAt": local.ends_at, "targetMs": l.target_ms, "activeMs": l.active_ms, "idleMs": l.idle_ms,
        "offComputerMs": l.off_computer_ms, "present": present(records, org, &g.email, &l.day).await?,
        "dayOff": sheet.day_off(g, &local.day),
    }))
}

/// The stored projects of a day: id (empty for none), name, active time.
pub fn projects(sum: &Document) -> Vec<(String, String, i64)> {
    let rows = sum.get_array("projects").cloned().unwrap_or_default();
    rows.iter()
        .filter_map(Bson::as_document)
        .map(|p| (text(p, "id"), text(p, "name"), int(p, "activeMs")))
        .collect()
}

/// `apps` of a stored day as JSON.
pub fn apps(sum: Option<&Document>) -> Value {
    let rows = sum
        .and_then(|d| d.get_array("apps").ok())
        .cloned()
        .unwrap_or_default();
    bson(&rows).map_or(json!([]), Bson::into_relaxed_extjson)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(day: &str, worked: i64, target: i64) -> Line {
        Line {
            day: day.into(),
            worked_ms: worked,
            active_ms: worked,
            target_ms: target,
            ..Line::default()
        }
    }

    #[test]
    fn a_day_is_compared_with_its_target() {
        let today = "2026-03-10";
        let said = |l: Line| status(&l, None, today);
        assert_eq!(said(line("2026-03-09", 10, 10)), "done");
        assert_eq!(said(line("2026-03-09", 9, 10)), "short");
        assert_eq!(said(line("2026-03-09", 0, 10)), "none");
        assert_eq!(said(line(today, 1, 10)), "today");
        assert_eq!(said(line("2026-03-11", 0, 10)), "future");
        let off = Off {
            kind: "holiday",
            name: "New Year".into(),
        };
        assert_eq!(
            status(&line("2026-03-09", 5, 0), Some(&off), today),
            "holiday"
        );
        assert_eq!(
            status(&line("2026-03-09", 5, 5), Some(&off), today),
            "done",
            "half a day off has a target"
        );
    }

    #[test]
    fn totals_expect_nothing_of_days_to_come() {
        let mut lines = vec![
            line("a", 5, 10),
            line("b", 12, 10),
            line("c", 3, 10),
            line("d", 0, 10),
        ];
        for (l, s) in lines.iter_mut().zip(["short", "done", "today", "future"]) {
            l.status = s;
        }
        lines[0].idle_ms = 5;
        let t = total(&lines);
        assert_eq!(
            (t.target_ms, t.worked_ms, t.missing_ms, t.over_ms),
            (30, 20, 5, 2)
        );
        assert_eq!(t.activity, Some(80));
        assert_eq!(total(&[]).activity, None);
    }

    #[test]
    fn targets_follow_the_week_holidays_and_leave() {
        let s = Settings::default();
        let g = Grant {
            email: "a@x.test".into(),
            ..Grant::default()
        };
        let leave =
            |from: &str, to: &str, half| (g.email.clone(), from.to_owned(), to.to_owned(), half);
        let off = DaysOff {
            holidays: HashMap::from([(
                "2026-03-12".into(),
                vec![Holiday::of(&doc! { "name": "Spring day" })],
            )]),
            places: HashMap::new(),
            leave: vec![
                leave("2026-03-10", "2026-03-10", true),
                leave("2026-03-11", "2026-03-16", false),
            ],
        };
        let of = |day: &str| {
            let (target, off) = off.target(&g, &s, day);
            (target / MINUTE, off.map(|o| o.kind))
        };
        assert_eq!(of("2026-03-09"), (480, None));
        assert_eq!(of("2026-03-10"), (240, Some("leave")));
        assert_eq!(of("2026-03-11"), (0, Some("leave")));
        assert_eq!(of("2026-03-12"), (0, Some("holiday")));
        assert_eq!(of("2026-03-14"), (0, Some("weekly")));
        let own = Grant {
            target: Some(60),
            days: Some(vec!["sat".into()]),
            ..g.clone()
        };
        assert_eq!(off.target(&own, &s, "2026-03-07"), (60 * MINUTE, None));
    }

    #[test]
    fn ranges_are_short_and_in_order() {
        assert_eq!(range("2026-01-30", "2026-02-01").unwrap().len(), 3);
        for (a, b) in [
            ("2026-02-02", "2026-02-01"),
            ("x", "2026-01-01"),
            ("2026-01-01", "2026-12-31"),
        ] {
            assert!(range(a, b).is_err(), "{a} {b}");
        }
        assert_eq!(activity(2, 1), Some(67));
    }
}
