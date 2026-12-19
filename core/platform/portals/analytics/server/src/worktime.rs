//! The Time Tracker dashboard, from what that portal tells: one total per person and day, and time claimed away from
//! the computer. A day's total is told again whenever it grows, so it is kept as it was told last, never added up.

use crate::business::{Board, Breakdown, Line, Table, Tile, Trend, day_span, top_slices};
use crate::period::{Window, parse_instant, rate, round1, series_from_days};
use crate::store::{self, int, s};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::events::Envelope;
use std::collections::{BTreeMap, HashMap, HashSet};

pub const DAYS: &str = "_work_days";
pub const CLAIMS: &str = "_work_claims";
const PORTAL: &str = "tracker";
/// People in the table.
const MOST_PEOPLE: usize = 100;

/// One person's day, in minutes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Day {
    pub employee: String,
    pub day: String,
    pub worked: f64,
    pub active: f64,
    pub off: f64,
    pub idle: f64,
    pub target: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Claim {
    pub day: String,
    pub minutes: f64,
    pub reason: String,
    pub status: String,
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    for name in [DAYS, CLAIMS] {
        store::coll(db, name)
            .create_index(store::index(doc! { "orgId": 1, "day": 1 }, false))
            .await?;
    }
    Ok(())
}

/// Keeps what the Time Tracker tells. Events may arrive twice or out of order: the newest telling stays.
pub async fn hear(db: &Database, ev: &Envelope) -> Result<(), mongodb::error::Error> {
    if ev.source != PORTAL || ev.org_id.is_empty() {
        return Ok(());
    }
    let parts: Vec<&str> = ev.kind.split('.').collect();
    let (name, what) = match parts[..] {
        [PORTAL, "daily-totals", what] => (DAYS, what),
        [PORTAL, "claims", what] => (CLAIMS, what),
        _ => return Ok(()),
    };
    let Some(id) = ev.data["id"].as_str() else {
        return Ok(());
    };
    let key = format!("{}|{id}", ev.org_id);
    let rows = store::coll(db, name);
    if what == "deleted" {
        rows.delete_one(doc! { "_id": key }).await?;
        return Ok(());
    }
    let v = &ev.data["values"];
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let minutes = |k: &str| v[k].as_f64().unwrap_or(0.0).max(0.0) as i64;
    let at = DateTime::from_millis(parse_instant(&ev.occurred_at).unwrap_or_else(store::now));
    let mut kept = doc! {
        "orgId": &ev.org_id, "at": at, "day": text("day"), "employee": text("employee").to_lowercase(),
    };
    if name == DAYS {
        for k in [
            "workedMinutes",
            "activeMinutes",
            "offComputerMinutes",
            "idleMinutes",
            "targetMinutes",
        ] {
            kept.insert(k, minutes(k));
        }
    } else {
        kept.insert("minutes", minutes("minutes"));
        kept.insert("reason", text("reason"));
        kept.insert("status", text("status"));
    }
    let older = doc! { "_id": key, "at": { "$lt": at } };
    match rows
        .update_one(older, doc! { "$set": kept })
        .upsert(true)
        .await
    {
        // The one kept is newer: the upsert would be a second one of the same id.
        Err(e) if store::is_duplicate(&e) => Ok(()),
        other => other.map(|_| ()),
    }
}

async fn rows(
    db: &Database,
    name: &str,
    org: &str,
    (first, last): &(String, String),
) -> Result<Vec<Document>, mongodb::error::Error> {
    store::coll(db, name)
        .find(doc! { "orgId": org, "day": { "$gte": first, "$lte": last } })
        .limit(store::MAX_ROWS)
        .await?
        .try_collect()
        .await
}

fn day_of(d: &Document) -> Day {
    let n = |k: &str| int(d, k) as f64;
    Day {
        employee: s(d, "employee"),
        day: s(d, "day"),
        worked: n("workedMinutes"),
        active: n("activeMinutes"),
        off: n("offComputerMinutes"),
        idle: n("idleMinutes"),
        target: n("targetMinutes"),
    }
}

fn claim_of(d: &Document) -> Claim {
    Claim {
        day: s(d, "day"),
        minutes: int(d, "minutes") as f64,
        reason: s(d, "reason"),
        status: s(d, "status"),
    }
}

fn hours(minutes: f64) -> f64 {
    round1(minutes / 60.0)
}

/// The figures of one period; every one None when nobody's time was told for it.
#[derive(Debug, Default, PartialEq)]
struct Figures {
    people: Option<f64>,
    hours: Option<f64>,
    per_day: Option<f64>,
    active: Option<f64>,
    idle: Option<f64>,
    target: Option<f64>,
    reached: Option<f64>,
    off: Option<f64>,
}

fn figures(days: &[Day]) -> Figures {
    if days.is_empty() {
        return Figures::default();
    }
    let sum = |f: fn(&Day) -> f64| days.iter().map(f).sum::<f64>();
    let at_work: Vec<&Day> = days.iter().filter(|d| d.worked > 0.0).collect();
    let people: HashSet<&str> = at_work.iter().map(|d| d.employee.as_str()).collect();
    let due: Vec<&Day> = days.iter().filter(|d| d.target > 0.0).collect();
    let reached = due.iter().filter(|d| d.worked >= d.target).count();
    let (worked, active, idle) = (sum(|d| d.worked), sum(|d| d.active), sum(|d| d.idle));
    Figures {
        people: Some(people.len() as f64),
        hours: Some(hours(worked)),
        per_day: (!at_work.is_empty()).then(|| hours(worked / at_work.len() as f64)),
        active: rate(active, worked),
        idle: rate(idle, active + idle),
        // Time over the target of one day does not make up for another: the whole is compared.
        target: rate(
            due.iter().map(|d| d.worked).sum(),
            due.iter().map(|d| d.target).sum(),
        ),
        reached: rate(reached as f64, due.len() as f64),
        off: Some(hours(sum(|d| d.off))),
    }
}

fn tiles(now: &Figures, before: &Figures, waiting: Option<f64>) -> Vec<Tile> {
    type Line = (
        &'static str,
        &'static str,
        fn(&Figures) -> Option<f64>,
        &'static str,
        bool,
        &'static str,
    );
    let lines: [Line; 8] = [
        (
            "tracker-people",
            "People at work",
            |f| f.people,
            "number",
            true,
            "With any time worked in the period.",
        ),
        (
            "tracker-hours",
            "Hours worked",
            |f| f.hours,
            "number",
            true,
            "At the computer, and approved time away from it.",
        ),
        (
            "tracker-hours-a-day",
            "Hours per person and day",
            |f| f.per_day,
            "number",
            true,
            "On days they worked.",
        ),
        (
            "tracker-target",
            "Of the target worked",
            |f| f.target,
            "percent",
            true,
            "Hours worked against the hours asked for, on days with a target.",
        ),
        (
            "tracker-target-days",
            "Days that reached the target",
            |f| f.reached,
            "percent",
            true,
            "Of every person’s days with a target.",
        ),
        (
            "tracker-active",
            "At the computer",
            |f| f.active,
            "percent",
            true,
            "The part of the hours worked.",
        ),
        (
            "tracker-idle",
            "Idle",
            |f| f.idle,
            "percent",
            false,
            "The timer ran and nothing was touched; it does not count as work.",
        ),
        (
            "tracker-off-computer",
            "Hours away from the computer",
            |f| f.off,
            "number",
            true,
            "Claimed and approved.",
        ),
    ];
    let mut out: Vec<Tile> = lines
        .into_iter()
        .map(|(key, label, of, format, higher_is_better, hint)| Tile {
            key: key.into(),
            label: label.into(),
            value: of(now),
            previous: of(before),
            format,
            higher_is_better,
            hint: hint.into(),
        })
        .collect();
    out.push(Tile {
        key: "tracker-claims-waiting".into(),
        label: "Hours waiting for approval".into(),
        value: waiting,
        previous: None,
        format: "number",
        higher_is_better: false,
        hint: "Time away from the computer nobody decided on yet.".into(),
    });
    out
}

/// `client-visit` is "Client visit": the reasons are each organization's own list.
pub fn words(key: &str) -> String {
    let t = key.replace(['-', '_'], " ");
    let mut c = t.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

fn table(days: &[Day]) -> Option<Table> {
    let mut people: BTreeMap<&str, Vec<&Day>> = BTreeMap::new();
    for d in days {
        people.entry(&d.employee).or_default().push(d);
    }
    let mut rows: Vec<(String, Vec<Option<f64>>)> = people
        .into_iter()
        .map(|(who, list)| {
            let own: Vec<Day> = list.into_iter().cloned().collect();
            let f = figures(&own);
            let worked = own.iter().filter(|d| d.worked > 0.0).count() as f64;
            (
                who.to_owned(),
                vec![Some(worked), f.hours, f.per_day, f.target, f.idle, f.off],
            )
        })
        .collect();
    rows.sort_by(|a, b| b.1[1].unwrap_or(0.0).total_cmp(&a.1[1].unwrap_or(0.0)));
    rows.truncate(MOST_PEOPLE);
    (!rows.is_empty()).then(|| Table {
        title: "By person".into(),
        columns: [
            ("Days worked", "number"),
            ("Hours", "number"),
            ("Hours a day", "number"),
            ("Of the target", "percent"),
            ("Idle", "percent"),
            ("Away (hours)", "number"),
        ]
        .map(|(n, f)| (n.to_owned(), f))
        .to_vec(),
        rows,
    })
}

fn board_from(days: &[Day], before: &[Day], claims: &[Claim], w: &Window) -> Board {
    let waiting = (!days.is_empty() || !claims.is_empty()).then(|| {
        let all = claims.iter().filter(|c| c.status == "pending");
        hours(all.map(|c| c.minutes).sum())
    });
    let per_bucket = |f: fn(&Day) -> f64| -> Vec<f64> {
        series_from_days(days.iter().map(|d| (d.day.as_str(), f(d))), w)
            .into_iter()
            .map(hours)
            .collect()
    };
    let line = |key: &str, label: &str, values: Vec<f64>| Line {
        key: key.into(),
        label: label.into(),
        values,
    };
    let mut reasons: HashMap<String, f64> = HashMap::new();
    for c in claims.iter().filter(|c| c.status == "approved") {
        *reasons.entry(c.reason.clone()).or_default() += c.minutes / 60.0;
    }
    let mut breakdowns = Vec::new();
    if !reasons.is_empty() {
        breakdowns.push(Breakdown {
            key: "tracker-reasons".into(),
            title: "Hours away from the computer, by reason".into(),
            format: "number",
            slices: top_slices(reasons, 8, words),
        });
    }
    Board {
        tiles: tiles(&figures(days), &figures(before), waiting),
        trends: vec![Trend {
            key: "tracker-hours".into(),
            title: "Hours worked and asked for".into(),
            format: "number",
            buckets: w.buckets.clone(),
            series: vec![
                line("worked", "Worked", per_bucket(|d| d.worked)),
                line("target", "Target", per_bucket(|d| d.target)),
                line("idle", "Idle", per_bucket(|d| d.idle)),
            ],
        }],
        breakdowns,
        table: table(days),
    }
}

pub async fn board(db: &Database, org: &str, w: &Window) -> Result<Board, mongodb::error::Error> {
    let span = day_span(w.from, w.to, w.offset);
    let prev = day_span(w.prev_from, w.prev_to, w.offset);
    let days: Vec<Day> = rows(db, DAYS, org, &span)
        .await?
        .iter()
        .map(day_of)
        .collect();
    let before: Vec<Day> = rows(db, DAYS, org, &prev)
        .await?
        .iter()
        .map(day_of)
        .collect();
    let claims: Vec<Claim> = rows(db, CLAIMS, org, &span)
        .await?
        .iter()
        .map(claim_of)
        .collect();
    Ok(board_from(&days, &before, &claims, w))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(employee: &str, day: &str, [worked, active, off, idle, target]: [f64; 5]) -> Day {
        Day {
            employee: employee.into(),
            day: day.into(),
            worked,
            active,
            off,
            idle,
            target,
        }
    }

    #[test]
    fn counts_the_hours_of_a_team() {
        let days = [
            day(
                "asha@acme.com",
                "2026-12-01",
                [480.0, 420.0, 60.0, 30.0, 480.0],
            ),
            day(
                "asha@acme.com",
                "2026-12-02",
                [240.0, 240.0, 0.0, 0.0, 480.0],
            ),
            // A holiday: no target, nothing worked.
            day("ravi@acme.com", "2026-12-01", [0.0, 0.0, 0.0, 0.0, 0.0]),
        ];
        assert_eq!(
            figures(&days),
            Figures {
                people: Some(1.0),
                hours: Some(12.0),
                per_day: Some(6.0),
                active: Some(91.7),
                idle: Some(4.3),
                target: Some(75.0),
                reached: Some(50.0),
                off: Some(1.0),
            }
        );
        let t = table(&days).unwrap();
        assert_eq!(t.rows[0].0, "asha@acme.com");
        assert_eq!(t.rows[0].1[0], Some(2.0));
        assert_eq!(t.rows[1].1[2], None, "nobody worked: no average");
    }

    #[test]
    fn nothing_told_is_not_nothing_worked() {
        let none = tiles(&Figures::default(), &Figures::default(), None);
        assert!(
            none.iter()
                .all(|t| t.value.is_none() && t.previous.is_none())
        );
        assert!(table(&[]).is_none());
        assert_eq!(
            (words("client-visit"), words("")),
            ("Client visit".into(), String::new())
        );
    }
}
