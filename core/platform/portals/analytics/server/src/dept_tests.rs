//! The dashboard of manual testing: the runs of cases by hand that the Tests portal told about
//! (`tests.manual-runs.*`), how many cases passed, failed, were blocked or are still left, and per environment.

use crate::business::{Board, Slice, Tile};
use crate::departments::{count, down, grouped, line, made, or, parts, table, trend, up};
use crate::facts::{self, Fact};
use crate::period::{Window, rate};
use mongodb::Database;

pub const AREA: &str = "manual";
const RESULTS: [(&str, &str); 5] = [
    ("passed", "Passed"),
    ("failed", "Failed"),
    ("blocked", "Blocked"),
    ("skipped", "Skipped"),
    ("left", "Not run yet"),
];

fn sum(list: &[&Fact], key: &str) -> f64 {
    list.iter().filter_map(|f| f.num(key)).sum()
}

/// Passed of the cases that ran (passed, failed or blocked); None when none ran.
fn pass_rate(list: &[&Fact]) -> Option<f64> {
    let ran = sum(list, "passed") + sum(list, "failed") + sum(list, "blocked");
    rate(sum(list, "passed"), ran)
}

fn finished(f: &Fact) -> bool {
    f.text("status") == "finished"
}

pub fn manual_board([now, before]: [&[Fact]; 2], w: &Window) -> Board {
    let (now, before): (Vec<&Fact>, Vec<&Fact>) = (now.iter().collect(), before.iter().collect());
    let both = |f: &dyn Fn(&[&Fact]) -> Option<f64>| [f(&now), f(&before)];
    let total = |key: &'static str| move |l: &[&Fact]| Some(sum(l, key));
    let tiles: Vec<Tile> = vec![
        up(
            "manual-runs",
            "Runs started",
            "number",
            both(&|l| Some(l.len() as f64)),
            "Manual runs begun in the period.",
        ),
        up(
            "manual-finished",
            "Runs finished",
            "number",
            both(&|l| Some(count(l, |f| finished(f)))),
            "",
        ),
        up(
            "manual-pass-rate",
            "Pass rate",
            "percent",
            both(&pass_rate),
            "Passed cases of those that ran: passed, failed or blocked.",
        ),
        down(
            "manual-failed",
            "Failed cases",
            "number",
            both(&total("failed")),
            "",
        ),
        down(
            "manual-blocked",
            "Blocked cases",
            "number",
            both(&total("blocked")),
            "",
        ),
        down(
            "manual-left",
            "Cases not run yet",
            "number",
            both(&total("left")),
            "In runs of the period that are still open or were finished early.",
        ),
    ];
    let started = now.iter().filter_map(|f| f.created.map(|at| (at, 1.0)));
    let ended = now
        .iter()
        .filter_map(|f| f.reached.get("finished").map(|at| (*at, 1.0)));
    let runs = trend(
        "manual-days",
        "Runs per day",
        "number",
        vec![
            line("started", "Started", started, w),
            line("finished", "Finished", ended, w),
        ],
        w,
    );
    let slices = RESULTS
        .iter()
        .map(|(key, label)| Slice {
            key: (*key).into(),
            label: (*label).into(),
            value: sum(&now, key),
        })
        .filter(|s| s.value > 0.0)
        .collect();
    let by_environment = grouped(now.iter().copied(), |f| {
        or(f.text("environment"), "No environment")
    });
    let rows = table(
        "By environment",
        &[
            ("Runs", "number"),
            ("Cases", "number"),
            ("Pass rate", "percent"),
            ("Failed", "number"),
        ],
        by_environment,
        |l| {
            vec![
                Some(l.len() as f64),
                Some(sum(l, "total")),
                pass_rate(l),
                Some(sum(l, "failed")),
            ]
        },
    );
    Board {
        tiles,
        trends: vec![runs],
        breakdowns: vec![parts(
            "manual-results",
            "Results of the cases",
            "number",
            slices,
        )],
        table: rows,
    }
}

pub async fn manual(db: &Database, org: &str, w: &Window) -> Result<Board, mongodb::error::Error> {
    let [now, before] = made(db, org, facts::MANUAL_RUNS, w).await?;
    Ok(manual_board([&now, &before], w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fact, fortnight, noon, value};
    use serde_json::json;

    #[test]
    fn counts_runs_and_their_cases() {
        let w = fortnight();
        let mut done = fact(
            3,
            json!({ "status": "finished", "environment": "Staging", "total": 10, "passed": 7, "failed": 2, "blocked": 1, "left": 0 }),
        );
        done.reached.insert("finished".into(), noon(4));
        let open = fact(
            5,
            json!({ "status": "open", "total": 4, "passed": 1, "failed": 0, "blocked": 0, "skipped": 1, "left": 2 }),
        );
        let b = manual_board([&[done, open], &[]], &w);
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(of("manual-runs"), Some(2.0));
        assert_eq!(of("manual-finished"), Some(1.0));
        assert_eq!(of("manual-pass-rate"), rate(8.0, 11.0));
        assert_eq!(of("manual-failed"), Some(2.0));
        assert_eq!(of("manual-left"), Some(2.0));
        assert_eq!(b.tiles[2].previous, None, "nothing ran before");
        let keys: Vec<&str> = b.breakdowns[0]
            .slices
            .iter()
            .map(|s| s.key.as_str())
            .collect();
        assert_eq!(keys, ["passed", "failed", "blocked", "skipped", "left"]);
        let t = b.table.unwrap();
        let names: Vec<&str> = t.rows.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(names, ["No environment", "Staging"]);
        assert_eq!(b.trends[0].series[1].values.iter().sum::<f64>(), 1.0);
    }

    #[test]
    fn without_runs_there_is_no_rate_and_no_table() {
        let b = manual_board([&[], &[]], &fortnight());
        assert_eq!(value(&b.tiles, "manual-pass-rate"), None);
        assert!(b.table.is_none() && b.breakdowns[0].slices.is_empty());
    }
}
