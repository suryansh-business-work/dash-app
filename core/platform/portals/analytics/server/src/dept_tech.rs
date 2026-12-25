//! Two dashboards of what Tech tells: the errors of an organization's own apps by release (`tech.error-groups.*`), and
//! trust and safety: sign-in checks and requests to delete an account. Nobody is named: neither the
//! error's text nor an email, an IP address or a place is kept.

use crate::business::Board;
use crate::departments::{count, down, grouped, line, made, or, parts, sums, table, trend, up};
use crate::facts::{self, Fact};
use crate::period::{Window, rate};
use crate::worktime::words;
use mongodb::Database;
use mongodb::bson::Document;

pub const ERRORS: &str = "errors";
pub const SAFETY: &str = "safety";
const MOST: usize = 10;
type DbResult<T> = Result<T, mongodb::error::Error>;

fn is(f: &Fact, status: &str) -> bool {
    f.text("status") == status
}

fn times(list: &[&Fact]) -> f64 {
    list.iter().filter_map(|f| f.num("count")).sum()
}

fn came_back(f: &Fact) -> bool {
    f.num("regressions").is_some_and(|n| n > 0.0)
}

fn slices(
    list: &[&Fact],
    key: &str,
    none: &str,
    name: fn(&str) -> String,
) -> Vec<crate::business::Slice> {
    let by = sums(list.iter().copied(), |f| (or(f.text(key), none), 1.0));
    crate::business::top_slices(by, MOST, name)
}

/// `all`: every error there is, for what is open and was solved now.
pub fn errors_board(all: &[Fact], [now, before]: [&[Fact]; 2], w: &Window) -> Board {
    let (now, before): (Vec<&Fact>, Vec<&Fact>) = (now.iter().collect(), before.iter().collect());
    let all: Vec<&Fact> = all.iter().collect();
    let both = |f: &dyn Fn(&[&Fact]) -> Option<f64>| [f(&now), f(&before)];
    let solved = |from: i64, to: i64| {
        Some(count(&all, |f| {
            is(f, "resolved")
                && f.reached
                    .get("resolved")
                    .is_some_and(|t| (from..to).contains(t))
        }))
    };
    let tiles = vec![
        down(
            "errors-new",
            "New errors",
            "number",
            both(&|l| Some(l.len() as f64)),
            "Different errors first seen in the period; the same one counts once.",
        ),
        down(
            "errors-times",
            "Times they happened",
            "number",
            both(&|l| Some(times(l))),
            "Of the new errors, until now.",
        ),
        down(
            "errors-open",
            "Open errors",
            "number",
            [Some(count(&all, |f| is(f, "open"))), None],
            "Of any age, now.",
        ),
        up(
            "errors-solved",
            "Solved",
            "number",
            [solved(w.from, w.to), solved(w.prev_from, w.prev_to)],
            "Marked as resolved in the period.",
        ),
        down(
            "errors-back",
            "Open again",
            "number",
            [Some(count(&all, |f| is(f, "open") && came_back(f))), None],
            "Were solved once and came back.",
        ),
    ];
    let made = now.iter().filter_map(|f| Some((f.created?, 1.0)));
    let ended = all
        .iter()
        .filter(|f| is(f, "resolved"))
        .filter_map(|f| Some((*f.reached.get("resolved")?, 1.0)));
    let days = vec![
        line("new", "New", made, w),
        line("solved", "Solved", ended, w),
    ];
    let rows = table(
        "By the release that brought them",
        &[
            ("New errors", "number"),
            ("Times", "number"),
            ("Still open", "number"),
            ("Came back", "number"),
        ],
        grouped(now.iter().copied(), |f| {
            or(f.text("firstRelease"), "No release")
        }),
        |l| {
            vec![
                Some(l.len() as f64),
                Some(times(l)),
                Some(count(l, |f| is(f, "open"))),
                Some(count(l, |f| came_back(f))),
            ]
        },
    );
    Board {
        tiles,
        trends: vec![trend(
            "errors-days",
            "New and solved errors",
            "number",
            days,
            w,
        )],
        breakdowns: vec![
            parts(
                "errors-apps",
                "New errors by app",
                "number",
                slices(&now, "app", "No app", str::to_owned),
            ),
            parts(
                "errors-platforms",
                "New errors by platform",
                "number",
                slices(&now, "platform", "No platform", str::to_owned),
            ),
        ],
        table: rows,
    }
}

pub async fn errors(db: &Database, org: &str, w: &Window) -> DbResult<Board> {
    let all = facts::all(db, org, facts::ERRORS, Document::new()).await?;
    let [now, before] = made(db, org, facts::ERRORS, w).await?;
    Ok(errors_board(&all, [&now, &before], w))
}

fn refused(list: &[&Fact]) -> Option<f64> {
    let failed = count(list, is_refused);
    rate(
        failed,
        failed + count(list, |f| f.text("outcome") == "passed"),
    )
}

fn is_refused(f: &&Fact) -> bool {
    f.text("outcome") == "failed"
}

fn asked(list: &[&Fact]) -> Option<f64> {
    Some(count(list, |f| {
        !matches!(f.text("exceptionStatus"), "" | "none")
    }))
}

pub fn safety_board(checks: &[Vec<Fact>; 2], deletions: &[Vec<Fact>; 2], w: &Window) -> Board {
    let checks: [Vec<&Fact>; 2] = [0, 1].map(|i| checks[i].iter().collect());
    let deletions: [Vec<&Fact>; 2] = [0, 1].map(|i| deletions[i].iter().collect());
    let of = |l: &[Vec<&Fact>; 2], f: &dyn Fn(&[&Fact]) -> Option<f64>| [f(&l[0]), f(&l[1])];
    let all = |l: &[&Fact]| Some(l.len() as f64);
    let with = |status: &'static str| move |l: &[&Fact]| Some(count(l, |f| is(f, status)));
    let tiles = vec![
        up(
            "safety-checks",
            "Sign-in checks",
            "number",
            of(&checks, &all),
            "Sign-ins your apps reported.",
        ),
        down(
            "safety-refused",
            "Failed checks",
            "percent",
            of(&checks, &refused),
            "Of the checks that passed or failed.",
        ),
        down(
            "safety-exceptions",
            "Exceptions asked for",
            "number",
            of(&checks, &asked),
            "By people whose check failed.",
        ),
        down(
            "safety-deletions",
            "Accounts to delete",
            "number",
            of(&deletions, &all),
            "People who asked for it in the period.",
        ),
        down(
            "safety-waiting",
            "Of these still waiting",
            "number",
            of(&deletions, &with("pending")),
            "In their waiting time, or not decided yet.",
        ),
        up(
            "safety-withdrawn",
            "Of these withdrawn",
            "number",
            of(&deletions, &with("cancelled")),
            "People who changed their mind.",
        ),
    ];
    let failed: Vec<&Fact> = checks[0]
        .iter()
        .filter(|f| is_refused(f))
        .copied()
        .collect();
    let at = |l: &[&Fact]| -> Vec<(i64, f64)> {
        l.iter().filter_map(|f| Some((f.created?, 1.0))).collect()
    };
    let days = vec![
        line("refused", "Failed sign-in checks", at(&failed), w),
        line("deletions", "Accounts to delete", at(&deletions[0]), w),
    ];
    let rows = table(
        "Sign-in checks by app",
        &[
            ("Checks", "number"),
            ("Failed", "percent"),
            ("Exceptions asked for", "number"),
        ],
        grouped(checks[0].iter().copied(), |f| or(f.text("app"), "No app")),
        |l| vec![all(l), refused(l), asked(l)],
    );
    Board {
        tiles,
        trends: vec![trend(
            "safety-days",
            "What happened per day",
            "number",
            days,
            w,
        )],
        breakdowns: vec![
            parts(
                "safety-methods",
                "Failed checks by method",
                "number",
                slices(&failed, "method", "", words),
            ),
            parts(
                "safety-ways",
                "Accounts to delete, by how people asked",
                "number",
                slices(&deletions[0], "channel", "", words),
            ),
        ],
        table: rows,
    }
}

pub async fn safety(db: &Database, org: &str, w: &Window) -> DbResult<Board> {
    let checks = made(db, org, facts::LOGIN_CHECKS, w).await?;
    let deletions = made(db, org, facts::DELETIONS, w).await?;
    Ok(safety_board(&checks, &deletions, w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fact, fortnight, noon, value};
    use serde_json::json;

    #[test]
    fn errors_stand_by_the_release_that_brought_them() {
        let new = fact(
            3,
            json!({ "status": "open", "count": 12, "app": "Shop", "firstRelease": "2.1", "regressions": 1 }),
        );
        let mut solved = fact(
            4,
            json!({ "status": "resolved", "count": 3, "app": "Shop", "firstRelease": "2.1" }),
        );
        solved.reached.insert("resolved".into(), noon(5));
        let old = fact(-90, json!({ "status": "open", "count": 1 }));
        let all = [new.clone(), solved.clone(), old];
        let b = errors_board(&all, [&[new, solved], &[]], &fortnight());
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(
            (of("errors-new"), of("errors-times"), of("errors-open")),
            (Some(2.0), Some(15.0), Some(2.0))
        );
        assert_eq!(
            (of("errors-solved"), of("errors-back")),
            (Some(1.0), Some(1.0))
        );
        assert_eq!(b.breakdowns[1].slices[0].label, "No platform");
        assert_eq!(
            b.table.unwrap().rows,
            [("2.1".to_owned(), [2.0, 15.0, 1.0, 1.0].map(Some).to_vec())]
        );
    }

    #[test]
    fn safety_counts_checks_and_deletions() {
        let check = |outcome: &str, exception: &str| {
            fact(
                2,
                json!({ "app": "Shop", "method": "device", "outcome": outcome, "exceptionStatus": exception }),
            )
        };
        let checks = [
            vec![
                check("passed", "none"),
                check("failed", "pending"),
                check("pending", ""),
            ],
            vec![],
        ];
        let deletion =
            |status: &str, channel: &str| fact(4, json!({ "status": status, "channel": channel }));
        let deletions = [
            vec![deletion("pending", "app"), deletion("cancelled", "email")],
            vec![],
        ];
        let b = safety_board(&checks, &deletions, &fortnight());
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(
            (
                of("safety-checks"),
                of("safety-refused"),
                of("safety-exceptions")
            ),
            (Some(3.0), Some(50.0), Some(1.0))
        );
        assert_eq!(
            (
                of("safety-deletions"),
                of("safety-waiting"),
                of("safety-withdrawn")
            ),
            (Some(2.0), Some(1.0), Some(1.0))
        );
        assert_eq!(b.trends[0].series[0].values.iter().sum::<f64>(), 1.0);
        assert_eq!(
            b.table.unwrap().rows,
            [("Shop".to_owned(), vec![Some(3.0), Some(50.0), Some(1.0)])]
        );
        assert_eq!(b.breakdowns[0].slices[0].label, "Device");
    }
}
