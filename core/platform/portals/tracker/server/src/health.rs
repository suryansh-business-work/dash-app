//! How each running project is doing: how much of the work is done, the hours used of its budget, open bugs and the
//! calendar, one number out of a hundred, and the reasons for it in codes the page puts into words. Worst first.

use crate::billing;
use crate::store::HOUR;
use mongodb::bson::DateTime;
use portal_engine::error::ApiResult;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::civil_from_days;
use serde::Serialize;
use serde_json::Value;

/// Something that costs a project points: what it is, and the number that goes with it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reason {
    pub code: &'static str,
    pub n: i64,
    #[serde(skip)]
    cost: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub id: String,
    pub name: String,
    pub client: String,
    pub status: String,
    pub score: i64,
    /// `good`, `watch` or `risk`.
    pub level: &'static str,
    pub reasons: Vec<Reason>,
    pub tasks: i64,
    pub done: i64,
    /// Percent of the points (of the tasks, where nobody gives points).
    pub progress: i64,
    pub used_ms: i64,
    pub budget_hours: Option<f64>,
    pub open_bugs: i64,
    pub late: i64,
    pub start_date: String,
    pub end_date: String,
    /// Percent of the days between start and end that are over.
    pub elapsed: Option<i64>,
}

fn say<'a>(r: &'a RecordView, k: &str) -> &'a str {
    r.values.get(k).and_then(Value::as_str).unwrap_or_default()
}

/// The day's number since 1970, of `YYYY-MM-DD`.
fn day(date: &str) -> Option<i64> {
    let at = DateTime::parse_rfc3339_str(format!("{date}T00:00:00Z")).ok()?;
    Some(at.timestamp_millis().div_euclid(24 * HOUR))
}

fn percent(part: f64, all: f64) -> i64 {
    if all <= 0.0 {
        return 0;
    }
    #[allow(clippy::cast_possible_truncation)]
    let n = (part / all * 100.0).round() as i64;
    n
}

/// `overdue`: milestones that were missed, or are due and not met.
fn judge(h: &mut Health, today: i64, overdue: i64) {
    let mut add = |code, n: i64, cost: i64| {
        if n > 0 && cost > 0 {
            h.reasons.push(Reason { code, n, cost });
        }
    };
    let left = h.tasks - h.done;
    let ends = day(&h.end_date);
    let past = ends.map_or(0, |e| today - e);
    if left > 0 {
        add("ended", past, 40);
    }
    #[allow(clippy::cast_precision_loss)]
    let used = h
        .budget_hours
        .map_or(0, |b| percent(h.used_ms as f64 / HOUR as f64, b));
    if used > 100 {
        add("over-budget", used, 30);
    } else if used >= 50 && used - h.progress > 20 {
        add("budget-ahead", used, 15);
    }
    if past <= 0 && h.tasks > 0 {
        let behind = h.elapsed.unwrap_or(0) - h.progress;
        add(
            "behind",
            behind,
            if behind > 15 { (behind / 2).min(30) } else { 0 },
        );
    }
    add("milestones", overdue, (overdue * 10).min(20));
    add("late", h.late, (h.late * 3).min(15));
    add(
        "bugs",
        h.open_bugs,
        if h.open_bugs >= 3 {
            (h.open_bugs * 2).min(20)
        } else {
            0
        },
    );
    h.reasons.sort_by_key(|r| std::cmp::Reverse(r.cost));
    h.score = (100 - h.reasons.iter().map(|r| r.cost).sum::<i64>()).max(0);
    h.level = match h.score {
        80.. => "good",
        55..80 => "watch",
        _ => "risk",
    };
}

pub async fn all(records: &Records, org: &str) -> ApiResult<Vec<Health>> {
    let every = serde_json::Map::new();
    let (tasks, milestones) = (
        records.all(org, "tasks", &every).await?,
        records.all(org, "milestones", &every).await?,
    );
    let used = billing::used(records, org).await?;
    let today = DateTime::now().timestamp_millis().div_euclid(24 * HOUR);
    let now = civil_from_days(today);
    let mut out = Vec::new();
    for p in records.all(org, "projects", &every).await? {
        if ["closed", "completed"].contains(&say(&p, "status")) {
            continue;
        }
        let mine: Vec<&RecordView> = tasks
            .iter()
            .filter(|t| say(t, "project") == p.id && say(t, "type") != "epic")
            .collect();
        let is_done = |t: &&&RecordView| say(t, "status") == "done";
        let points = |t: &RecordView| t.values.get("points").and_then(Value::as_f64);
        let pointed = mine.iter().any(|t| points(t).is_some_and(|n| n > 0.0));
        let weight = |t: &&RecordView| {
            if pointed {
                points(t).unwrap_or(0.0)
            } else {
                1.0
            }
        };
        let sum: f64 = mine.iter().map(weight).sum();
        let finished: f64 = mine.iter().filter(is_done).map(weight).sum();
        let count = |f: &dyn Fn(&RecordView) -> bool| {
            let n = mine
                .iter()
                .filter(|t| say(t, "status") != "done" && f(t))
                .count();
            i64::try_from(n).unwrap_or(i64::MAX)
        };
        let before = |date: &str| !date.is_empty() && date < now.as_str();
        let (used_ms, budget_hours) = used.get(&p.id).copied().unwrap_or_default();
        let created = p.created_at.chars().take(10).collect::<String>();
        let start = Some(say(&p, "startDate"))
            .filter(|d| !d.is_empty())
            .unwrap_or(&created);
        let mut h = Health {
            id: p.id.clone(),
            name: say(&p, "name").to_owned(),
            client: say(&p, "client").to_owned(),
            status: say(&p, "status").to_owned(),
            tasks: i64::try_from(mine.len()).unwrap_or(i64::MAX),
            done: i64::try_from(mine.iter().filter(is_done).count()).unwrap_or(i64::MAX),
            progress: percent(finished, sum),
            used_ms,
            budget_hours,
            open_bugs: count(&|t| say(t, "type") == "bug"),
            late: count(&|t| before(say(t, "dueDate"))),
            start_date: start.to_owned(),
            end_date: say(&p, "endDate").to_owned(),
            ..Health::default()
        };
        if let (Some(from), Some(to)) = (day(start), day(&h.end_date))
            && to > from
        {
            h.elapsed = Some(((today - from) * 100 / (to - from)).clamp(0, 100));
        }
        let missed = milestones.iter().filter(|m| {
            say(m, "project") == p.id
                && (say(m, "status") == "missed"
                    || say(m, "status") != "hit" && before(say(m, "dueDate")))
        });
        judge(
            &mut h,
            today,
            i64::try_from(missed.count()).unwrap_or(i64::MAX),
        );
        out.push(h);
    }
    out.sort_by_key(|h| (h.score, h.name.to_lowercase()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn judged(mut h: Health, overdue: i64) -> (i64, &'static str, Vec<&'static str>) {
        judge(&mut h, day("2026-06-15").unwrap(), overdue);
        (h.score, h.level, h.reasons.iter().map(|r| r.code).collect())
    }

    #[test]
    fn a_project_is_judged_by_work_hours_bugs_and_the_calendar() {
        let calm = Health {
            tasks: 10,
            done: 5,
            progress: 50,
            elapsed: Some(55),
            end_date: "2026-07-01".into(),
            ..Health::default()
        };
        assert_eq!(judged(calm.clone(), 0), (100, "good", vec![]));
        let ahead = Health {
            budget_hours: Some(10.0),
            used_ms: 8 * HOUR,
            ..calm.clone()
        };
        assert_eq!(judged(ahead, 0), (85, "good", vec!["budget-ahead"]));
        let slow = Health {
            elapsed: Some(90),
            late: 2,
            open_bugs: 4,
            ..calm.clone()
        };
        assert_eq!(
            judged(slow, 0),
            (66, "watch", vec!["behind", "bugs", "late"])
        );
        let lost = Health {
            end_date: "2026-06-01".into(),
            budget_hours: Some(1.0),
            used_ms: 2 * HOUR,
            ..calm
        };
        assert_eq!(
            judged(lost, 1),
            (20, "risk", vec!["ended", "over-budget", "milestones"])
        );
        assert_eq!(judged(Health::default(), 0), (100, "good", vec![]));
    }
}
