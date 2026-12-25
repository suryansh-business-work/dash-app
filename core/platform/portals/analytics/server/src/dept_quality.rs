//! The dashboards of automated testing, from what the Tests portal tells: the runs its CI reports sent
//! (`tests.test-runs.*`) with the coverage of each project, and the stress tests (`tests.stress-runs.*`) by scenario.

use crate::business::{Board, Slice};
use crate::departments::{
    average, carried, count, down, grouped, line, made, or, parts, sums, table, trend, up,
};
use crate::facts::{self, Fact};
use crate::period::{Window, rate, round1};
use crate::worktime::words;
use mongodb::Database;
use mongodb::bson::Document;
use std::collections::HashMap;

pub const RUNS: &str = "automated";
pub const STRESS: &str = "stress";
const NO_PROJECT: &str = "No project";
const COVERAGE: [&str; 3] = ["lineCoverage", "branchCoverage", "functionCoverage"];
type DbResult<T> = Result<T, mongodb::error::Error>;

fn sum(list: &[&Fact], key: &str) -> f64 {
    list.iter().filter_map(|f| f.num(key)).sum()
}

fn is(f: &Fact, status: &str) -> bool {
    f.text("status") == status
}

fn highest(list: &[&Fact], key: &str) -> Option<f64> {
    list.iter().filter_map(|f| f.num(key)).reduce(f64::max)
}

/// The value of the newest run that measured it.
fn newest(list: &[&Fact], key: &str) -> Option<f64> {
    let measured = list.iter().filter(|f| f.num(key).is_some());
    measured.max_by_key(|f| f.created).and_then(|f| f.num(key))
}

/// The coverage of each project's newest run, averaged over the projects.
fn covered(list: &[&Fact], key: &str) -> Option<f64> {
    let by_project = grouped(list.iter().copied(), |f| f.text("project").to_owned());
    average(by_project.values().filter_map(|l| newest(l, key)))
}

/// Runs that passed, of those that passed or failed.
fn runs_passed(list: &[&Fact]) -> Option<f64> {
    let ended = count(list, |f| is(f, "passed") || is(f, "failed"));
    rate(count(list, |f| is(f, "passed")), ended)
}

/// Tests that passed, of those that ran.
fn tests_passed(list: &[&Fact]) -> Option<f64> {
    let passed = sum(list, "passed");
    rate(passed, passed + sum(list, "failed"))
}

/// What the newest coverage is above or below the one of the period before, in points.
fn points_gained(now: &[&Fact], before: &[&Fact], project: &str) -> Option<f64> {
    let of = |list: &[&Fact]| {
        let own: Vec<&Fact> = list
            .iter()
            .filter(|f| f.text("project") == project)
            .copied()
            .collect();
        newest(&own, COVERAGE[0])
    };
    Some(round1(of(now)? - of(before)?))
}

pub fn runs_board(
    [now, before]: [&[Fact]; 2],
    names: &HashMap<String, String>,
    w: &Window,
) -> Board {
    let (now, before): (Vec<&Fact>, Vec<&Fact>) = (now.iter().collect(), before.iter().collect());
    let both = |f: &dyn Fn(&[&Fact]) -> Option<f64>| [f(&now), f(&before)];
    let tiles = vec![
        up(
            "automated-runs",
            "Runs",
            "number",
            both(&|l| Some(l.len() as f64)),
            "Runs your CI reported in the period.",
        ),
        up(
            "automated-run-pass-rate",
            "Runs that passed",
            "percent",
            both(&runs_passed),
            "Of those that passed or failed.",
        ),
        up(
            "automated-test-pass-rate",
            "Tests that passed",
            "percent",
            both(&tests_passed),
            "Of the tests that ran in all runs.",
        ),
        down(
            "automated-failed",
            "Failed tests",
            "number",
            both(&|l| Some(sum(l, "failed"))),
            "",
        ),
        down(
            "automated-flaky",
            "Flaky tests",
            "number",
            both(&|l| Some(sum(l, "flaky"))),
            "Failed first and passed when tried again.",
        ),
        down(
            "automated-time",
            "Average run",
            "duration",
            both(&|l| average(l.iter().filter_map(|f| f.num("durationMs")))),
            "",
        ),
        up(
            "automated-lines",
            "Line coverage",
            "percent",
            both(&|l| covered(l, COVERAGE[0])),
            "The newest of each project, averaged.",
        ),
        up(
            "automated-branches",
            "Branch coverage",
            "percent",
            both(&|l| covered(l, COVERAGE[1])),
            "The newest of each project, averaged.",
        ),
    ];
    let per_day = |status: &'static str| {
        now.iter()
            .filter(move |f| is(f, status))
            .filter_map(|f| Some((f.created?, 1.0)))
    };
    let mut trends = vec![trend(
        "automated-days",
        "Runs per day",
        "number",
        vec![
            line("passed", "Passed", per_day("passed"), w),
            line("failed", "Failed", per_day("failed"), w),
        ],
        w,
    )];
    let measured = now.iter().filter_map(|f| {
        Some((
            f.text("project").to_owned(),
            f.created?,
            f.num(COVERAGE[0])?,
        ))
    });
    let course = carried("lines", "Line coverage", measured, w, |l| {
        average(l.iter().copied())
    });
    trends.extend(course.map(|c| c.titled("automated-coverage", "Line coverage", "percent")));
    let kinds = sums(now.iter().copied(), |f| (f.text("kind").to_owned(), 1.0));
    let kinds = crate::business::top_slices(kinds, 10, words);
    let by_project = grouped(now.iter().copied(), |f| f.text("project").to_owned());
    let name = |id: &str| or(names.get(id).map_or("", String::as_str), NO_PROJECT);
    let named = by_project.into_iter().map(|(id, l)| (name(&id), l));
    let rows = table(
        "Coverage by project",
        &[
            ("Runs", "number"),
            ("Runs that passed", "percent"),
            ("Lines", "percent"),
            ("Lines, points gained", "number"),
            ("Branches", "percent"),
            ("Functions", "percent"),
        ],
        named.collect(),
        |l| {
            let gained = l
                .first()
                .and_then(|f| points_gained(&now, &before, f.text("project")));
            vec![
                Some(l.len() as f64),
                runs_passed(l),
                newest(l, COVERAGE[0]),
                gained,
                newest(l, COVERAGE[1]),
                newest(l, COVERAGE[2]),
            ]
        },
    );
    Board {
        tiles,
        trends,
        breakdowns: vec![parts("automated-kinds", "Runs by kind", "number", kinds)],
        table: rows,
    }
}

pub async fn runs(db: &Database, org: &str, w: &Window) -> DbResult<Board> {
    let [now, before] = made(db, org, facts::TEST_RUNS, w).await?;
    let projects = facts::all(db, org, facts::TEST_PROJECTS, Document::new()).await?;
    let names = projects
        .iter()
        .map(|p| (p.id.clone(), p.text("name").to_owned()))
        .collect();
    Ok(runs_board([&now, &before], &names, w))
}

/// Failed requests of all requests, in percent.
fn error_rate(list: &[&Fact]) -> Option<f64> {
    rate(sum(list, "errors"), sum(list, "requests"))
}

pub fn stress_board([now, before]: [&[Fact]; 2], w: &Window) -> Board {
    let (now, before): (Vec<&Fact>, Vec<&Fact>) = (now.iter().collect(), before.iter().collect());
    let both = |f: &dyn Fn(&[&Fact]) -> Option<f64>| [f(&now), f(&before)];
    let speed = |l: &[&Fact]| average(l.iter().filter_map(|f| f.num("rps")));
    let tiles = vec![
        up(
            "stress-runs",
            "Stress tests",
            "number",
            both(&|l| Some(l.len() as f64)),
            "Started in the period.",
        ),
        up(
            "stress-completed",
            "Completed",
            "number",
            both(&|l| Some(count(l, |f| is(f, "completed")))),
            "Ran to their end.",
        ),
        up(
            "stress-requests",
            "Requests",
            "number",
            both(&|l| Some(sum(l, "requests"))),
            "",
        ),
        down(
            "stress-errors",
            "Failed requests",
            "percent",
            both(&error_rate),
            "Of all requests that were sent.",
        ),
        up(
            "stress-rps",
            "Requests per second",
            "number",
            both(&speed),
            "The average of the runs.",
        ),
        down(
            "stress-p95",
            "Slowest p95",
            "duration",
            both(&|l| highest(l, "p95Ms")),
            "95 of 100 answers came within this time, in the slowest run.",
        ),
        up(
            "stress-users",
            "Most users at once",
            "number",
            both(&|l| highest(l, "peakUsers")),
            "",
        ),
    ];
    let started = now.iter().filter_map(|f| Some((f.created?, 1.0)));
    let failed = now
        .iter()
        .filter(|f| ["failed", "error", "timed-out"].contains(&f.text("status")))
        .filter_map(|f| Some((f.created?, 1.0)));
    let days = vec![
        line("started", "Started", started, w),
        line("failed", "Failed or never ran", failed, w),
    ];
    let states: Vec<Slice> = crate::business::top_slices(
        sums(now.iter().copied(), |f| (f.text("status").to_owned(), 1.0)),
        10,
        words,
    );
    let rows = table(
        "By scenario",
        &[
            ("Runs", "number"),
            ("Completed", "number"),
            ("Failed requests", "percent"),
            ("Requests per second", "number"),
            ("Slowest p95", "duration"),
            ("Slowest p99", "duration"),
            ("Most users", "number"),
        ],
        grouped(now.iter().copied(), |f| match f.text("scenario") {
            "" => "No scenario".into(),
            s => words(s),
        }),
        |l| {
            vec![
                Some(l.len() as f64),
                Some(count(l, |f| is(f, "completed"))),
                error_rate(l),
                speed(l),
                highest(l, "p95Ms"),
                highest(l, "p99Ms"),
                highest(l, "peakUsers"),
            ]
        },
    );
    Board {
        tiles,
        trends: vec![trend(
            "stress-days",
            "Stress tests per day",
            "number",
            days,
            w,
        )],
        breakdowns: vec![parts("stress-states", "How they ended", "number", states)],
        table: rows,
    }
}

pub async fn stress(db: &Database, org: &str, w: &Window) -> DbResult<Board> {
    let [now, before] = made(db, org, facts::STRESS_RUNS, w).await?;
    Ok(stress_board([&now, &before], w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fact, fortnight, value};
    use serde_json::json;

    #[test]
    fn coverage_is_the_newest_of_each_project() {
        let w = fortnight();
        let names = HashMap::from([("p1".to_owned(), "Shop".to_owned())]);
        let run = |day, project: &str, status: &str, lines: f64| {
            fact(
                day,
                json!({ "project": project, "kind": "unit", "status": status, "passed": 8, "failed": 2, "flaky": 1, "durationMs": 1000, "lineCoverage": lines }),
            )
        };
        let e2e = fact(
            9,
            json!({ "project": "p1", "kind": "e2e", "status": "no-results" }),
        );
        let now = [
            e2e,
            run(8, "p1", "passed", 90.0),
            run(3, "p1", "failed", 70.0),
            run(4, "", "passed", 50.0),
        ];
        let before = [run(-5, "p1", "passed", 60.5)];
        let b = runs_board([&now, &before], &names, &w);
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(of("automated-runs"), Some(4.0));
        assert_eq!(of("automated-run-pass-rate"), rate(2.0, 3.0));
        assert_eq!(of("automated-test-pass-rate"), Some(80.0));
        assert_eq!(
            (of("automated-failed"), of("automated-flaky")),
            (Some(6.0), Some(3.0))
        );
        assert_eq!(
            (of("automated-lines"), of("automated-branches")),
            (Some(70.0), None)
        );
        let t = b.table.unwrap();
        assert_eq!(
            t.rows[0],
            (
                "Shop".into(),
                vec![Some(3.0), Some(50.0), Some(90.0), Some(29.5), None, None]
            )
        );
        assert_eq!(t.rows[1].0, NO_PROJECT);
        // The coverage of a day is what was known by then: 70, with the other project 60, then 70.
        assert_eq!(
            b.trends[1].series[0].values[..6],
            [70.0, 60.0, 60.0, 60.0, 60.0, 70.0]
        );
        let none = runs_board([&[], &[]], &names, &w);
        assert!(none.table.is_none() && none.trends.len() == 1);
        assert_eq!(value(&none.tiles, "automated-lines"), None);
    }

    #[test]
    fn stress_tests_stand_by_scenario() {
        let run = |day, scenario: &str, status: &str, errors: f64, p95: f64| {
            fact(
                day,
                json!({ "scenario": scenario, "status": status, "requests": 100, "errors": errors, "rps": 20, "p95Ms": p95, "peakUsers": 50 }),
            )
        };
        let now = [
            run(2, "spike", "completed", 5.0, 300.0),
            run(3, "spike", "failed", 15.0, 900.0),
            fact(4, json!({ "status": "error" })),
        ];
        let b = stress_board([&now, &[]], &fortnight());
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(
            (of("stress-runs"), of("stress-completed")),
            (Some(3.0), Some(1.0))
        );
        assert_eq!(
            (of("stress-errors"), of("stress-p95")),
            (Some(10.0), Some(900.0))
        );
        assert_eq!(b.trends[0].series[1].values.iter().sum::<f64>(), 2.0);
        let t = b.table.unwrap();
        assert_eq!((t.rows[0].0.as_str(), t.rows[0].1[0]), ("Spike", Some(2.0)));
        assert_eq!(
            (t.rows[1].0.as_str(), t.rows[1].1[2]),
            ("No scenario", None)
        );
    }
}
