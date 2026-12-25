//! The department dashboards: payments, payouts, support, people, staff targets, legal, website forms, links and
//! coupons, tests, social accounts, errors, safety and stored files. Their numbers come from what those portals told about single records (facts.rs). Analytics knows nothing
//! from before it listened: until then a figure is empty, and it is compared only with a period it heard all of.

use crate::business::{Board, Breakdown, Line, Slice, Table, Tile, Trend};
use crate::facts::{self, Fact};
use crate::period::{Window, bucket_of_day, day_key, series_from_days};
use crate::{
    dept_buyers, dept_files, dept_money, dept_people, dept_quality, dept_reach, dept_social,
    dept_tech, dept_tests, installs, link_clicks,
};
use mongodb::Database;
use std::collections::{BTreeMap, HashMap};

/// A dashboard, the portals its numbers come from and the records it is made of.
pub struct Department {
    pub area: &'static str,
    /// Who may open all of these sees it without being an owner or admin (readers.rs).
    pub portals: &'static [&'static str],
    facts: &'static [&'static str],
}

const fn of(
    area: &'static str,
    portals: &'static [&'static str],
    facts: &'static [&'static str],
) -> Department {
    Department {
        area,
        portals,
        facts,
    }
}

pub const DEPARTMENTS: [Department; 19] = [
    of("payments", &["finance"], &[facts::PAYMENTS, facts::RETRIES]),
    of(
        "payouts",
        &["finance"],
        &[facts::PAYOUTS, facts::WITHDRAWALS],
    ),
    of(
        "money",
        &["finance"],
        &[
            facts::PAYMENTS,
            facts::REFUNDS,
            facts::PAYOUTS,
            facts::WITHDRAWALS,
        ],
    ),
    of("customers", &["ecomm"], &[facts::CUSTOMERS]),
    of("messages", &["communications"], &[facts::MESSAGES]),
    of(
        "campaigns",
        &["marketing"],
        &[facts::CAMPAIGNS, facts::RECIPIENTS],
    ),
    of("content", &["marketing"], &[facts::CONTENT, facts::POSTS]),
    of("support", &["support"], &[facts::TICKETS]),
    of("people", &["hr"], &[facts::EMPLOYEES]),
    of("staff", &["hr"], &[facts::STAFF_TARGETS]),
    of("legal", &["legal"], &[facts::POLICIES, facts::ACCEPTANCES]),
    of("forms", &["website"], &[facts::FORMS]),
    of(
        "links",
        &["marketing"],
        &[facts::LINKS, facts::COUPONS, facts::ORDERS],
    ),
    of(dept_tests::AREA, &["tests"], &[facts::MANUAL_RUNS]),
    of(dept_quality::RUNS, &["tests"], &[facts::TEST_RUNS]),
    of(
        dept_social::AREA,
        &["marketing"],
        &[facts::ACCOUNTS, facts::POSTS],
    ),
    of(dept_tech::ERRORS, &["tech"], &[facts::ERRORS]),
    of(
        dept_tech::SAFETY,
        &["tech"],
        &[facts::LOGIN_CHECKS, facts::DELETIONS],
    ),
    of(dept_files::AREA, &["uploads"], &[facts::FILES]),
];

pub fn department(area: &str) -> Option<&'static Department> {
    DEPARTMENTS.iter().find(|d| d.area == area)
}

/// When Analytics first heard what this dashboard is made of.
pub async fn since(
    db: &Database,
    org: &str,
    area: &str,
) -> Result<Option<i64>, mongodb::error::Error> {
    let Some(d) = department(area) else {
        return Ok(None);
    };
    let records = facts::since(db, org, d.facts).await?;
    if area != "links" {
        return Ok(records);
    }
    let clicks = link_clicks::since(db, org).await?;
    Ok(records.into_iter().chain(clicks).min())
}

/// Empties what is not known: everything before anything was heard, and a compared period that was not heard whole.
pub fn known(tiles: &mut [Tile], since: Option<i64>, w: &Window) {
    for t in tiles {
        if since.is_none() {
            t.value = None;
        }
        if since.is_none_or(|s| s > w.prev_from) {
            t.previous = None;
        }
    }
}

pub async fn load(
    db: &Database,
    org: &str,
    area: &str,
    w: &Window,
    now: i64,
) -> Result<Option<Board>, mongodb::error::Error> {
    let mut board = match area {
        "payments" => dept_money::payments(db, org, w).await?,
        "payouts" => dept_money::payouts(db, org, w, now).await?,
        "links" => dept_money::links(db, org, w).await?,
        "money" => dept_buyers::money(db, org, w).await?,
        "customers" => dept_buyers::customers(db, org, w, now).await?,
        "messages" => dept_reach::messages(db, org, w).await?,
        "campaigns" => dept_reach::campaigns(db, org, w).await?,
        "content" => dept_reach::content(db, org, w).await?,
        "support" => dept_people::support(db, org, w, now).await?,
        "people" => dept_people::people(db, org, w).await?,
        "staff" => dept_people::staff(db, org, w, now).await?,
        "legal" => dept_people::legal(db, org, w).await?,
        "forms" => dept_people::forms(db, org, w).await?,
        dept_tests::AREA => dept_tests::manual(db, org, w).await?,
        dept_quality::RUNS => dept_quality::runs(db, org, w).await?,
        dept_social::AREA => dept_social::social(db, org, w).await?,
        dept_tech::ERRORS => dept_tech::errors(db, org, w).await?,
        dept_tech::SAFETY => dept_tech::safety(db, org, w).await?,
        dept_files::AREA => dept_files::files(db, org, w).await?,
        installs::AREA => return installs::board(db, org, w).await.map(Some),
        _ => return Ok(None),
    };
    known(&mut board.tiles, since(db, org, area).await?, w);
    Ok(Some(board))
}

// ---- What the dashboards share ----

/// A figure of both periods where more is better.
pub fn up(
    key: &str,
    label: &str,
    format: &'static str,
    [value, previous]: [Option<f64>; 2],
    hint: &str,
) -> Tile {
    Tile {
        key: key.into(),
        label: label.into(),
        value,
        previous,
        format,
        higher_is_better: true,
        hint: hint.into(),
    }
}

/// One where less is better.
pub fn down(
    key: &str,
    label: &str,
    format: &'static str,
    values: [Option<f64>; 2],
    hint: &str,
) -> Tile {
    Tile {
        higher_is_better: false,
        ..up(key, label, format, values, hint)
    }
}

/// The records made in the period and in the compared one.
pub async fn made(
    db: &Database,
    org: &str,
    of: &str,
    w: &Window,
) -> Result<[Vec<Fact>; 2], mongodb::error::Error> {
    Ok([
        facts::made_between(db, org, of, (w.from, w.to)).await?,
        facts::made_between(db, org, of, (w.prev_from, w.prev_to)).await?,
    ])
}

pub fn count<T>(list: &[T], is: impl Fn(&T) -> bool) -> f64 {
    list.iter().filter(|x| is(x)).count() as f64
}

/// An amount to the cent: adding many up leaves dust behind.
pub fn rounded(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// The average of what is known; None when nothing is.
pub fn average(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values.fold((0.0, 0.0), |(sum, n), v| (sum + v, n + 1.0));
    (n > 0.0).then(|| crate::period::round1(sum / n))
}

/// Adds up `value` per name, leaving out what has none.
pub fn sums<'a>(
    list: impl IntoIterator<Item = &'a Fact>,
    of: impl Fn(&Fact) -> (String, f64),
) -> HashMap<String, f64> {
    let mut out = HashMap::new();
    for (name, n) in list.into_iter().map(of) {
        if !name.is_empty() && n != 0.0 {
            *out.entry(name).or_default() += n;
        }
    }
    out
}

/// A line of the trend: what happened at these instants, added up per bucket.
pub fn line(
    key: &str,
    label: &str,
    points: impl IntoIterator<Item = (i64, f64)>,
    w: &Window,
) -> Line {
    let inside = points
        .into_iter()
        .filter(|(at, _)| (w.from..w.to).contains(at));
    let days: Vec<(String, f64)> = inside.map(|(at, n)| (day_key(at, w.offset), n)).collect();
    Line {
        key: key.into(),
        label: label.into(),
        values: series_from_days(days.iter().map(|(d, n)| (d.as_str(), *n)), w),
    }
}

pub fn trend(key: &str, title: &str, format: &'static str, series: Vec<Line>, w: &Window) -> Trend {
    Trend {
        key: key.into(),
        title: title.into(),
        format,
        buckets: w.buckets.clone(),
        series,
    }
}

/// One line of figures that last until the next is told, like followers or a coverage.
pub struct Course {
    buckets: Vec<String>,
    line: Line,
}

impl Course {
    pub fn titled(self, key: &str, title: &str, format: &'static str) -> Trend {
        Trend {
            key: key.into(),
            title: title.into(),
            format,
            buckets: self.buckets,
            series: vec![self.line],
        }
    }
}

/// What was known at the end of each bucket: `told` names a part, when it was told and its value, and `all` makes one
/// figure of the last values of every part. Buckets before the first telling are left out: they would read as zero.
/// None when nothing was told by the end of the period.
pub fn carried(
    key: &str,
    label: &str,
    told: impl IntoIterator<Item = (String, i64, f64)>,
    w: &Window,
    all: impl Fn(&[f64]) -> Option<f64>,
) -> Option<Course> {
    let mut told: Vec<(String, i64, f64)> = told.into_iter().filter(|t| t.1 < w.to).collect();
    told.sort_by_key(|t| t.1);
    let mut told = told.into_iter().peekable();
    let mut last: BTreeMap<String, f64> = BTreeMap::new();
    let (mut buckets, mut values) = (Vec::new(), Vec::new());
    for bucket in &w.buckets {
        let by_then = |t: &(String, i64, f64)| {
            bucket_of_day(&day_key(t.1, w.offset), w.granularity) <= *bucket
        };
        while let Some((part, _, n)) = told.next_if(by_then) {
            last.insert(part, n);
        }
        let known: Vec<f64> = last.values().copied().collect();
        if let Some(n) = (!known.is_empty()).then(|| all(&known)).flatten() {
            buckets.push(bucket.clone());
            values.push(n);
        }
    }
    let line = Line {
        key: key.into(),
        label: label.into(),
        values,
    };
    (!buckets.is_empty()).then_some(Course { buckets, line })
}

pub fn parts(key: &str, title: &str, format: &'static str, slices: Vec<Slice>) -> Breakdown {
    Breakdown {
        key: key.into(),
        title: title.into(),
        format,
        slices,
    }
}

/// The most rows of a table.
const MOST_ROWS: usize = 100;

/// One row per group, the biggest in the first column first; None without a group.
pub fn table<T>(
    title: &str,
    columns: &[(&str, &'static str)],
    groups: BTreeMap<String, Vec<T>>,
    row: impl Fn(&[T]) -> Vec<Option<f64>>,
) -> Option<Table> {
    let mut rows: Vec<(String, Vec<Option<f64>>)> = groups
        .into_iter()
        .map(|(name, list)| (name, row(&list)))
        .collect();
    let first = |r: &(String, Vec<Option<f64>>)| r.1.first().copied().flatten().unwrap_or(0.0);
    rows.sort_by(|a, b| first(b).total_cmp(&first(a)));
    rows.truncate(MOST_ROWS);
    (!rows.is_empty()).then(|| Table {
        title: title.into(),
        columns: columns.iter().map(|(n, f)| ((*n).to_owned(), *f)).collect(),
        rows,
    })
}

pub fn grouped<'a>(
    list: impl IntoIterator<Item = &'a Fact>,
    name: impl Fn(&Fact) -> String,
) -> BTreeMap<String, Vec<&'a Fact>> {
    let mut out: BTreeMap<String, Vec<&Fact>> = BTreeMap::new();
    for f in list {
        out.entry(name(f)).or_default().push(f);
    }
    out
}

/// `text`, or these words when it says nothing.
pub fn or(text: &str, words: &str) -> String {
    if text.is_empty() { words } else { text }.to_owned()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::period::{DAY_MS, parse_instant};
    use serde_json::{Value, json};

    /// A record told by its portal, made on `day` of December 2026 at noon.
    pub fn fact(day: i64, values: Value) -> Fact {
        Fact {
            id: format!("r{day}"),
            values: values.as_object().cloned().unwrap(),
            created: Some(noon(day)),
            ..Fact::default()
        }
    }

    pub fn noon(day: i64) -> i64 {
        parse_instant("2026-12-01T12:00:00Z").unwrap() + (day - 1) * DAY_MS
    }

    /// The fourteen days to the end of 14 December 2026.
    pub fn fortnight() -> Window {
        crate::period::last_days(14, 0, noon(14) + DAY_MS / 2)
    }

    pub fn value(tiles: &[Tile], key: &str) -> Option<f64> {
        tiles.iter().find(|t| t.key == key).unwrap().value
    }

    #[test]
    fn what_was_not_heard_is_not_zero() {
        let w = fortnight();
        let of = |since| {
            let mut t = [up("a-b", "A", "number", [Some(0.0), Some(0.0)], "")];
            known(&mut t, since, &w);
            (t[0].value, t[0].previous)
        };
        assert_eq!(of(None), (None, None));
        assert_eq!(of(Some(w.from)), (Some(0.0), None));
        assert_eq!(of(Some(w.prev_from)), (Some(0.0), Some(0.0)));
    }

    #[test]
    fn groups_and_adds_up() {
        let list = [
            fact(1, json!({ "who": "Asha", "n": 2 })),
            fact(2, json!({ "who": "Ravi", "n": 5 })),
            fact(3, json!({ "n": 1 })),
        ];
        let by_name = grouped(&list, |f| or(f.text("who"), "Nobody"));
        let total = |l: &[&Fact]| vec![l.iter().map(|f| f.num("n")).sum()];
        let t = table("T", &[("N", "number")], by_name, total).unwrap();
        let names: Vec<&str> = t.rows.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(names, ["Ravi", "Asha", "Nobody"]);
        let by = sums(&list, |f| {
            (f.text("who").to_owned(), f.num("n").unwrap_or(0.0))
        });
        assert_eq!(by.len(), 2);
        assert_eq!(average([1.0, 2.0].into_iter()), Some(1.5));
        assert_eq!(average(std::iter::empty()), None);
        assert!(table("T", &[], BTreeMap::<String, Vec<i32>>::new(), |_| vec![]).is_none());
    }
}
