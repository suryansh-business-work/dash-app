//! The platform team's dashboards: the machine, the database, how fast things answer, background jobs and
//! configuration keys. They describe the one server every organization shares, so only the platform team opens them
//! (routes.rs, the export and the tool ask first), and they are no dashboards of an organization: alerts, reports,
//! mails and own dashboards read `boards::load`, which does not know them.

use crate::business::{Board, Line, Table, Tile, Trend, top_slices};
use crate::departments::{average, count, down, known, line, parts, table, trend, up};
use crate::dept_quality;
use crate::facts;
use crate::period::{DAY_MS, PeriodQuery, Window, bucket_of_day, day_key, iso, rate, round1};
use crate::readings::{self, Happened, Numbers, PLATFORM, Reading};
use crate::routes::{scope, window_json};
use mongodb::Database;
use portal_engine::error::{ApiError, ApiResult};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

type DbResult<T> = Result<T, mongodb::error::Error>;
/// A dashboard, and since when what it is made of is known.
type Known = (Board, Option<i64>);

const AREAS: [&str; 6] = [
    "server",
    "database",
    "answers",
    "background",
    "keys",
    dept_quality::STRESS,
];
pub const REFUSAL: &str = "Technical dashboards are for dashapp's platform team.";
/// What the engine calls an error of a background job.
const JOB_ERRORS: [&str; 2] = ["ScheduleError", "JobError"];
const MOST_SLICES: usize = 10;
const MB: f64 = 1_048_576.0;

pub fn is_technical(area: &str) -> bool {
    AREAS.contains(&area)
}

/// One of them over a period, in the shape of every dashboard. That the caller may see it is the caller's to check.
pub async fn board_of(db: &Database, org: &str, area: &str, q: &PeriodQuery) -> ApiResult<Value> {
    let (w, _) = scope(db, org, q).await?;
    let (mut board, since) = match area {
        "server" => server(db, &w).await?,
        "database" => database(db, &w).await?,
        "answers" => answers(db, &w).await?,
        "background" => background(db, &w).await?,
        "keys" => keys(db, org, &w).await?,
        dept_quality::STRESS => (
            dept_quality::stress(db, org, &w).await?,
            facts::since(db, org, &[facts::STRESS_RUNS]).await?,
        ),
        _ => return Err(ApiError::not_found("No such dashboard.")),
    };
    known(&mut board.tiles, since, &w);
    Ok(json!({ "window": window_json(&w), "board": board, "since": since.map(iso) }))
}

// ---- What they share ----

/// The period and the compared one.
fn spans(w: &Window) -> [(i64, i64); 2] {
    [(w.from, w.to), (w.prev_from, w.prev_to)]
}

async fn both(db: &Database, org: &str, what: &str, w: &Window) -> DbResult<[Vec<Reading>; 2]> {
    let [now, before] = spans(w);
    Ok([
        readings::between(db, org, what, now).await?,
        readings::between(db, org, what, before).await?,
    ])
}

fn values<'a>(list: &'a [Reading], key: &'a str) -> impl Iterator<Item = f64> + 'a {
    list.iter().filter_map(move |r| r.v.get(key).copied())
}

fn usual(list: &[Reading], key: &str) -> Option<f64> {
    average(values(list, key))
}

fn highest(values: impl Iterator<Item = f64>) -> Option<f64> {
    values.reduce(f64::max).map(round1)
}

fn last(list: &[Reading], key: &str) -> Option<f64> {
    list.iter().rev().find_map(|r| r.v.get(key)).copied()
}

/// What to make of the values of one day, week or month.
type Fold = fn(&[f64]) -> Option<f64>;

fn mean(v: &[f64]) -> Option<f64> {
    average(v.iter().copied())
}

fn newest(v: &[f64]) -> Option<f64> {
    v.last().copied()
}

/// The measured value 95 of 100 stay under.
fn p95(v: &[f64]) -> Option<f64> {
    let mut all = v.to_vec();
    all.sort_by(f64::total_cmp);
    let at = (all.len() * 95).div_ceil(100);
    all.get(at.checked_sub(1)?).copied().map(round1)
}

/// The share of ones among ones and zeroes.
fn share(v: &[f64]) -> Option<f64> {
    rate(v.iter().sum(), v.len() as f64)
}

/// What was measured in each day, week or month.
type ByBucket = HashMap<String, Vec<f64>>;

/// `(key, name, what was measured when, what to make of it)`.
type Course<'a> = (&'a str, &'a str, Vec<(i64, f64)>, Fold);

/// A trend of measured values. A day nobody measured on is left out: it would read as zero.
fn measured(key: &str, title: &str, format: &'static str, lines: Vec<Course>, w: &Window) -> Trend {
    let mut all: Vec<(&str, &str, ByBucket, Fold)> = Vec::new();
    for (key, label, points, fold) in lines {
        let mut by = ByBucket::new();
        for (at, n) in points {
            let bucket = bucket_of_day(&day_key(at, w.offset), w.granularity);
            by.entry(bucket).or_default().push(n);
        }
        all.push((key, label, by, fold));
    }
    let held = |b: &&String| all.iter().any(|(_, _, by, _)| by.contains_key(*b));
    let buckets: Vec<String> = w.buckets.iter().filter(held).cloned().collect();
    let series = all.iter().map(|(key, label, by, fold)| {
        let one = |b: &String| by.get(b).and_then(|v| fold(v)).unwrap_or(0.0);
        Line {
            key: (*key).into(),
            label: (*label).into(),
            values: buckets.iter().map(one).collect(),
        }
    });
    Trend {
        key: key.into(),
        title: title.into(),
        format,
        series: series.collect(),
        buckets,
    }
}

fn course(list: &[Reading], key: &str) -> Vec<(i64, f64)> {
    let one = |r: &Reading| Some((r.at, *r.v.get(key)?));
    list.iter().filter_map(one).collect()
}

fn board(tiles: Vec<Tile>, trends: Vec<Trend>, table: Option<Table>) -> Board {
    Board {
        tiles,
        trends,
        breakdowns: Vec::new(),
        table,
    }
}

// ---- The machine ----

/// How often it started anew: the time it runs went back.
fn restarts(list: &[Reading]) -> f64 {
    let up: Vec<f64> = values(list, "up").collect();
    up.windows(2).filter(|p| p[1] < p[0]).count() as f64
}

fn server_board([now, before]: &[Vec<Reading>; 2], w: &Window) -> Board {
    let two = |f: &dyn Fn(&[Reading]) -> Option<f64>| [f(now), f(before)];
    let percent = |key, label, values, hint| down(key, label, "percent", values, hint);
    let tiles = vec![
        percent(
            "server-cpu",
            "Processor, usual",
            two(&|l| usual(l, "cpu")),
            "Average of a reading every five minutes",
        ),
        percent(
            "server-cpu-peak",
            "Processor, highest",
            two(&|l| highest(values(l, "cpu"))),
            "The busiest reading",
        ),
        percent(
            "server-memory",
            "Memory, usual",
            two(&|l| usual(l, "memory")),
            "In use, without what the system can give back",
        ),
        percent(
            "server-memory-peak",
            "Memory, highest",
            two(&|l| highest(values(l, "memory"))),
            "The fullest reading",
        ),
        percent(
            "server-disk",
            "Disk",
            two(&|l| last(l, "disk")),
            "Full at the end of the period",
        ),
        down(
            "server-load",
            "Load, usual",
            "number",
            two(&|l| usual(l, "load")),
            "Work waiting for a processor, over a minute",
        ),
        up(
            "server-running",
            "Running for",
            "days",
            [last(now, "up").map(|s| round1(s / 86_400.0)), None],
            "Since it was started last",
        ),
        down(
            "server-restarts",
            "Restarts",
            "number",
            two(&|l| Some(restarts(l))),
            "How often it was started anew",
        ),
    ];
    let mut days: BTreeMap<String, Vec<&Reading>> = BTreeMap::new();
    for r in now {
        days.entry(day_key(r.at, w.offset)).or_default().push(r);
    }
    let busiest = table(
        "Busiest days",
        &[
            ("Processor, highest", "percent"),
            ("Processor, usual", "percent"),
            ("Memory, highest", "percent"),
            ("Memory, usual", "percent"),
            ("Disk", "percent"),
        ],
        days,
        |l| {
            let of = |key: &str| -> Vec<f64> {
                l.iter().filter_map(|r| r.v.get(key).copied()).collect()
            };
            let (cpu, memory) = (of("cpu"), of("memory"));
            vec![
                highest(cpu.iter().copied()),
                mean(&cpu),
                highest(memory.iter().copied()),
                mean(&memory),
                newest(&of("disk")),
            ]
        },
    );
    let one = |key: &'static str, label: &'static str, fold: Fold| -> Course<'static> {
        (key, label, course(now, key), fold)
    };
    let used = vec![
        one("cpu", "Processor", mean),
        one("memory", "Memory", mean),
        one("disk", "Disk", newest),
    ];
    let trends = vec![
        measured("use", "Processor, memory and disk", "percent", used, w),
        measured("load", "Load", "number", vec![one("load", "Load", mean)], w),
    ];
    board(tiles, trends, busiest)
}

async fn server(db: &Database, w: &Window) -> DbResult<Known> {
    let lists = both(db, PLATFORM, "server", w).await?;
    let since = readings::since(db, PLATFORM, "server").await?;
    Ok((server_board(&lists, w), since))
}

// ---- The database ----

fn megabytes(bytes: f64) -> f64 {
    round1(bytes / MB)
}

fn on_disk(n: &Numbers) -> Option<f64> {
    Some(n.get("stored")? + n.get("indexes")?)
}

fn database_board([now, before]: &[Vec<Reading>; 2], w: &Window) -> Board {
    let two = |f: &dyn Fn(&[Reading]) -> Option<f64>| [f(now), f(before)];
    let of = |l: &[Reading], key: &str| values(l, key).collect::<Vec<_>>();
    let mut tiles = vec![
        down(
            "database-size",
            "Size (MB)",
            "number",
            two(&|l| l.last().and_then(|r| on_disk(&r.v)).map(megabytes)),
            "Data and indexes on the disk, at the end of the period",
        ),
        up(
            "database-records",
            "Records",
            "number",
            two(&|l| last(l, "records")),
            "At the end of the period",
        ),
        up(
            "database-collections",
            "Collections",
            "number",
            two(&|l| last(l, "collections")),
            "At the end of the period",
        ),
        down(
            "database-answer",
            "Answer time, usual",
            "duration",
            two(&|l| usual(l, "ms")),
            "How long a ping takes, every hour",
        ),
        down(
            "database-answer-p95",
            "Answer time, p95",
            "duration",
            two(&|l| p95(&of(l, "ms"))),
            "95 of 100 pings were faster",
        ),
        up(
            "database-answered",
            "Answered",
            "percent",
            two(&|l| share(&of(l, "answers"))),
            "Of the pings",
        ),
        down(
            "database-disk",
            "Disk",
            "percent",
            two(&|l| last(l, "disk")),
            "Full at the end of the period",
        ),
    ];
    if last(now, "connections").is_some() {
        tiles.push(down(
            "database-connections",
            "Connections, highest",
            "number",
            two(&|l| highest(values(l, "connections"))),
            "Open at once",
        ));
    }
    let named = |r: Option<&Reading>| -> BTreeMap<String, Numbers> {
        r.into_iter()
            .flat_map(|r| r.parts.iter().cloned())
            .collect()
    };
    let start = named(now.first());
    let each = named(now.last());
    let each = each.into_iter().map(|(name, end)| {
        let grew = on_disk(&end).zip(start.get(&name).and_then(on_disk));
        (name, vec![(end, grew.map(|(b, a)| b - a))])
    });
    let sizes = table(
        "Databases",
        &[
            ("Size (MB)", "number"),
            ("Grew by (MB)", "number"),
            ("Records", "number"),
        ],
        each.collect(),
        |l: &[(Numbers, Option<f64>)]| {
            let (end, grew) = &l[0];
            vec![
                on_disk(end).map(megabytes),
                grew.map(megabytes),
                end.get("records").copied(),
            ]
        },
    );
    let in_mb = |key: &str| -> Vec<(i64, f64)> {
        let all = course(now, key).into_iter();
        all.map(|(at, n)| (at, megabytes(n))).collect()
    };
    let size = vec![
        ("stored", "Data", in_mb("stored"), newest as Fold),
        ("indexes", "Indexes", in_mb("indexes"), newest),
    ];
    let trends = vec![
        measured("size", "Size (MB)", "number", size, w),
        usual_and_p95("answer", "Answer time (ms)", &course(now, "ms"), w),
    ];
    board(tiles, trends, sizes)
}

fn usual_and_p95(key: &str, title: &str, points: &[(i64, f64)], w: &Window) -> Trend {
    let lines = vec![
        ("usual", "Usual", points.to_vec(), mean as Fold),
        ("p95", "p95", points.to_vec(), p95),
    ];
    measured(key, title, "number", lines, w)
}

async fn database(db: &Database, w: &Window) -> DbResult<Known> {
    let lists = both(db, PLATFORM, "database", w).await?;
    let since = readings::since(db, PLATFORM, "database").await?;
    Ok((database_board(&lists, w), since))
}

// ---- How fast things answer ----

/// What was measured of the portals in one period.
#[derive(Default)]
struct Measured {
    asked: Vec<Reading>,
    calls: Vec<Happened>,
    /// Errors of servers that were not a background job's.
    errors: Vec<Happened>,
}

/// One time a portal was asked; `ms` is empty when it did not answer well.
struct Answer<'a> {
    portal: &'a str,
    at: i64,
    ms: Option<f64>,
}

impl Measured {
    fn answers(&self) -> Vec<Answer<'_>> {
        let of = |r: &'_ Reading| r.at;
        self.asked
            .iter()
            .flat_map(|r| r.parts.iter().map(move |(name, v)| (of(r), name, v)))
            .map(|(at, name, v)| Answer {
                portal: name,
                at,
                ms: v
                    .get("ms")
                    .copied()
                    .filter(|_| v.get("up").is_some_and(|u| *u > 0.0)),
            })
            .collect()
    }
}

fn times(list: &[&Answer]) -> Vec<f64> {
    list.iter().filter_map(|a| a.ms).collect()
}

fn there(list: &[&Answer]) -> Option<f64> {
    rate(count(list, |a| a.ms.is_some()), list.len() as f64)
}

fn took(list: &[&Happened]) -> Vec<f64> {
    list.iter().map(|c| c.ms).collect()
}

/// Calls and errors name a portal by its id, answers by its name.
fn portal_name(id: &str) -> String {
    let apps = &portal_engine::catalog::catalog().apps;
    let known = apps.iter().find(|a| a.id == id);
    known.map_or_else(|| id.to_owned(), |a| a.name.clone())
}

fn answers_board(both: &[Measured; 2], w: &Window) -> Board {
    let heard = [both[0].answers(), both[1].answers()];
    let refs = [0, 1].map(|i| heard[i].iter().collect::<Vec<&Answer>>());
    let calls = [0, 1].map(|i| both[i].calls.iter().collect::<Vec<&Happened>>());
    let of_answers = |f: &dyn Fn(&[&Answer]) -> Option<f64>| [f(&refs[0]), f(&refs[1])];
    let of_calls = |f: &dyn Fn(&[&Happened]) -> Option<f64>| [f(&calls[0]), f(&calls[1])];
    let tiles = vec![
        down(
            "answers-portals",
            "A portal answers in",
            "duration",
            of_answers(&|l| mean(&times(l))),
            "Each portal is asked for its health every 15 minutes, at the address people use",
        ),
        down(
            "answers-portals-p95",
            "Portals, p95",
            "duration",
            of_answers(&|l| p95(&times(l))),
            "95 of 100 answers were faster",
        ),
        up(
            "answers-there",
            "Portals there",
            "percent",
            of_answers(&there),
            "Answers that came and were well",
        ),
        up(
            "answers-calls",
            "Tool calls",
            "number",
            of_calls(&|l| Some(l.len() as f64)),
            "Calls of the portals' tools by AI apps",
        ),
        down(
            "answers-calls-usual",
            "A call takes",
            "duration",
            of_calls(&|l| mean(&took(l))),
            "Measured by the portal, with its work in the database",
        ),
        down(
            "answers-calls-p95",
            "Calls, p95",
            "duration",
            of_calls(&|l| p95(&took(l))),
            "95 of 100 calls were faster",
        ),
        down(
            "answers-calls-failed",
            "Calls that failed",
            "percent",
            of_calls(&|l| rate(count(l, |c| !c.ok), l.len() as f64)),
            "Refused ones too",
        ),
        down(
            "answers-errors",
            "Errors of the servers",
            "number",
            [0, 1].map(|i| Some(both[i].errors.len() as f64)),
            "The same error counts once a minute",
        ),
    ];
    let now = &both[0];
    let mut names: BTreeSet<String> = refs[0].iter().map(|a| a.portal.to_owned()).collect();
    names.extend(
        now.calls
            .iter()
            .chain(&now.errors)
            .map(|h| portal_name(&h.portal)),
    );
    let portals = table(
        "Portals",
        &[
            ("Answers, p95", "duration"),
            ("Answers, usual", "duration"),
            ("There", "percent"),
            ("Calls", "number"),
            ("Calls, p95", "duration"),
            ("Errors", "number"),
        ],
        names.into_iter().map(|n| (n.clone(), vec![n])).collect(),
        |n| {
            let mine = |h: &Happened| portal_name(&h.portal) == n[0];
            let heard: Vec<&Answer> = heard[0].iter().filter(|a| a.portal == n[0]).collect();
            let calls: Vec<&Happened> = now.calls.iter().filter(|c| mine(c)).collect();
            vec![
                p95(&times(&heard)),
                mean(&times(&heard)),
                there(&heard),
                Some(calls.len() as f64),
                p95(&took(&calls)),
                Some(count(&now.errors, mine)),
            ]
        },
    );
    let mut tools: HashMap<String, Vec<f64>> = HashMap::new();
    for c in &now.calls {
        let name = format!("{}: {}", portal_name(&c.portal), c.name);
        tools.entry(name).or_default().push(c.ms);
    }
    let slow = tools.into_iter().filter_map(|(n, v)| Some((n, p95(&v)?)));
    let points: Vec<(i64, f64)> = heard[0]
        .iter()
        .filter_map(|a| Some((a.at, a.ms?)))
        .collect();
    let calls: Vec<(i64, f64)> = now.calls.iter().map(|c| (c.at, c.ms)).collect();
    let errors = counted("errors", "Errors", now.errors.iter(), w);
    let trends = vec![
        usual_and_p95(
            "portals",
            "How long portals take to answer (ms)",
            &points,
            w,
        ),
        usual_and_p95("calls", "How long tool calls take (ms)", &calls, w),
        trend("errors", "Errors of the servers", "number", vec![errors], w),
    ];
    let slow = top_slices(slow.collect(), MOST_SLICES, str::to_owned);
    Board {
        breakdowns: vec![parts("slow", "Slowest tools, p95 (ms)", "number", slow)],
        ..board(tiles, trends, portals)
    }
}

fn counted<'a>(
    key: &str,
    label: &str,
    list: impl Iterator<Item = &'a Happened>,
    w: &Window,
) -> Line {
    line(key, label, list.map(|h| (h.at, 1.0)), w)
}

fn of_a_job(h: &Happened) -> bool {
    JOB_ERRORS.contains(&h.name.as_str())
}

async fn measured_in(db: &Database, times: (i64, i64)) -> DbResult<Measured> {
    let mut errors = readings::faults(db, times).await?;
    errors.retain(|h| !of_a_job(h));
    Ok(Measured {
        asked: readings::between(db, PLATFORM, "portals", times).await?,
        calls: readings::calls(db, times).await?,
        errors,
    })
}

async fn answers(db: &Database, w: &Window) -> DbResult<Known> {
    let [now, before] = spans(w);
    let both = [measured_in(db, now).await?, measured_in(db, before).await?];
    let since = readings::since(db, PLATFORM, "portals").await?;
    Ok((answers_board(&both, w), since))
}

// ---- Background jobs ----

fn background_board([now, before]: &[Vec<Happened>; 2], w: &Window) -> Board {
    let two = |f: &dyn Fn(&[Happened]) -> f64| [Some(f(now)), Some(f(before))];
    let late = |h: &Happened| h.at >= w.to - DAY_MS;
    let tiles = vec![
        down(
            "background-failed",
            "Runs that failed",
            "number",
            two(&|l| l.len() as f64),
            "The same failure counts once a minute",
        ),
        down(
            "background-failing",
            "Jobs that failed",
            "number",
            two(&|l| {
                let jobs: BTreeSet<_> = l.iter().map(|h| (&h.portal, &h.place)).collect();
                jobs.len() as f64
            }),
            "Different jobs with a failed run",
        ),
        down(
            "background-portals",
            "Portals with a failed job",
            "number",
            two(&|l| l.iter().map(|h| &h.portal).collect::<BTreeSet<_>>().len() as f64),
            "Different portals",
        ),
        down(
            "background-today",
            "Failed in the last day",
            "number",
            [Some(count(now, late)), None],
            "The last 24 hours of the period",
        ),
    ];
    let mut groups: BTreeMap<String, Vec<&Happened>> = BTreeMap::new();
    let mut portals: HashMap<String, f64> = HashMap::new();
    for h in now {
        let portal = portal_name(&h.portal);
        groups
            .entry(format!("{portal}: {}", h.place))
            .or_default()
            .push(h);
        *portals.entry(portal).or_default() += 1.0;
    }
    let jobs = table(
        "Jobs that failed",
        &[
            ("Failed runs", "number"),
            ("In the last day", "number"),
            ("Last failed, days ago", "days"),
        ],
        groups,
        |l| {
            let last = l.iter().map(|h| h.at).max();
            vec![
                Some(l.len() as f64),
                Some(count(l, |h| late(h))),
                last.map(|at| round1((w.to - at) as f64 / DAY_MS as f64)),
            ]
        },
    );
    let of = |kind: &'static str| now.iter().filter(move |h| h.name == kind);
    let lines = vec![
        counted("clock", "On a clock", of(JOB_ERRORS[0]), w),
        counted("queue", "Started by people or events", of(JOB_ERRORS[1]), w),
    ];
    let trends = vec![trend("failed", "Failed runs", "number", lines, w)];
    let portals = top_slices(portals, MOST_SLICES, str::to_owned);
    Board {
        breakdowns: vec![parts("portals", "Failed runs by portal", "number", portals)],
        ..board(tiles, trends, jobs)
    }
}

async fn background(db: &Database, w: &Window) -> DbResult<Known> {
    let [now, before] = spans(w);
    let mut lists = [
        readings::faults(db, now).await?,
        readings::faults(db, before).await?,
    ];
    for l in &mut lists {
        l.retain(of_a_job);
    }
    // Nobody tells of a run that went well. That Analytics listens at all shows in Tech's hourly readings.
    let since = readings::since(db, PLATFORM, "database").await?;
    Ok((background_board(&lists, w), since))
}

// ---- Configuration keys ----

fn keys_board([now, before]: &[Vec<Reading>; 2], w: &Window) -> Board {
    let two = |f: &dyn Fn(&[Reading]) -> Option<f64>| [f(now), f(before)];
    let tiles = vec![
        down(
            "keys-missing",
            "Missing",
            "number",
            two(&|l| last(l, "missing")),
            "Needed and not set, at the end of the period",
        ),
        up(
            "keys-set",
            "Set",
            "percent",
            two(&|l| rate(last(l, "set")?, last(l, "keys")?)),
            "Of the keys on the list",
        ),
        up(
            "keys-all",
            "Keys",
            "number",
            two(&|l| last(l, "keys")),
            "Each place a key is read in counts",
        ),
    ];
    let places: BTreeMap<String, Vec<Numbers>> = now
        .last()
        .into_iter()
        .flat_map(|r| r.parts.iter().cloned())
        .map(|(name, v)| (name, vec![v]))
        .collect();
    let lacking = places.iter().filter_map(|(name, v)| {
        let n = v[0].get("missing").filter(|n| **n > 0.0)?;
        Some((name.clone(), *n))
    });
    let lacking = top_slices(lacking.collect(), MOST_SLICES, str::to_owned);
    let services = table(
        "Services",
        &[("Missing", "number"), ("Set", "number"), ("Keys", "number")],
        places,
        |v| {
            ["missing", "set", "keys"]
                .map(|k| v[0].get(k).copied())
                .to_vec()
        },
    );
    let missing = vec![("missing", "Missing", course(now, "missing"), newest as Fold)];
    let trends = vec![measured("keys", "Missing keys", "number", missing, w)];
    Board {
        breakdowns: vec![parts("missing", "Missing by service", "number", lacking)],
        ..board(tiles, trends, services)
    }
}

/// The keys are the organization's own list in Tech.
async fn keys(db: &Database, org: &str, w: &Window) -> DbResult<Known> {
    let lists = both(db, org, "env-keys", w).await?;
    let since = readings::since(db, org, "env-keys").await?;
    Ok((keys_board(&lists, w), since))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fortnight, noon, value};

    type Named<'a> = &'a [(&'a str, f64)];

    fn reading(at: i64, v: Named, parts: &[(&str, Named)]) -> Reading {
        let numbers = |v: Named| v.iter().map(|(k, n)| ((*k).to_owned(), *n)).collect();
        let parts = parts.iter().map(|(n, v)| ((*n).to_owned(), numbers(v)));
        Reading {
            at,
            v: numbers(v),
            parts: parts.collect(),
        }
    }

    #[test]
    fn the_p95_is_a_measured_value() {
        let hundred: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(p95(&hundred), Some(95.0));
        assert_eq!((p95(&[7.0]), p95(&[])), (Some(7.0), None));
    }

    #[test]
    fn the_machine_is_told_by_its_readings() {
        let w = fortnight();
        let first = [("cpu", 10.0), ("disk", 40.0), ("up", 864_000.0)];
        let second = [("cpu", 90.0), ("disk", 41.0), ("up", 60.0)];
        let now = vec![
            reading(noon(12), &first, &[]),
            reading(noon(12) + 1, &second, &[]),
            reading(noon(14), &[("cpu", 20.0), ("up", 172_800.0)], &[]),
        ];
        let b = server_board(&[now, Vec::new()], &w);
        let of = |k| value(&b.tiles, k);
        assert_eq!(of("server-cpu"), Some(40.0));
        assert_eq!(of("server-cpu-peak"), Some(90.0));
        assert_eq!(of("server-disk"), Some(41.0));
        assert_eq!(of("server-running"), Some(2.0));
        assert_eq!(of("server-restarts"), Some(1.0));
        assert_eq!((of("server-memory"), b.tiles[0].previous), (None, None));
        // The 13th has no reading, so it is not drawn as zero.
        assert_eq!(b.trends[0].buckets, ["2026-12-12", "2026-12-14"]);
        assert_eq!(b.trends[0].series[0].values, [50.0, 20.0]);
        assert_eq!(b.table.unwrap().rows[0].0, "2026-12-12");
    }

    #[test]
    fn the_database_says_what_grew() {
        let w = fortnight();
        let at = |day, mb: f64| {
            let size = [("stored", mb * MB), ("indexes", MB), ("records", 10.0)];
            let more = [("ms", mb), ("answers", 1.0), ("connections", 5.0)];
            reading(
                noon(day),
                &[&size[..], &more[..]].concat(),
                &[("portal_tech", &size)],
            )
        };
        let b = database_board(&[vec![at(2, 3.0), at(14, 5.0)], vec![]], &w);
        assert_eq!(value(&b.tiles, "database-size"), Some(6.0));
        assert_eq!(value(&b.tiles, "database-answered"), Some(100.0));
        assert_eq!(value(&b.tiles, "database-connections"), Some(5.0));
        let row = b.table.unwrap().rows.remove(0);
        assert_eq!(row.0, "portal_tech");
        assert_eq!(row.1, [Some(6.0), Some(2.0), Some(10.0)]);
        let none = database_board(&[vec![], vec![]], &w);
        assert_eq!((none.tiles.len(), none.table), (7, None));
    }

    fn did(portal: &str, name: &str, day: i64, ms: f64, ok: bool) -> Happened {
        Happened {
            at: noon(day),
            portal: portal.into(),
            name: name.into(),
            place: "nightly.sweep".into(),
            ms,
            ok,
        }
    }

    #[test]
    fn answers_and_calls_are_measured_apart() {
        let w = fortnight();
        let well = [("ms", 100.0), ("up", 1.0)];
        let down = [("ms", 6000.0), ("up", 0.0)];
        let now = Measured {
            asked: vec![reading(noon(13), &[], &[("CRM", &well), ("HR", &down)])],
            calls: vec![
                did("crm", "list_leads", 13, 40.0, true),
                did("crm", "list_deals", 13, 60.0, false),
            ],
            errors: vec![did("crm", "ServerError", 13, 0.0, false)],
        };
        let b = answers_board(&[now, Measured::default()], &w);
        let of = |k| value(&b.tiles, k);
        // A portal that did not answer has no answer time.
        assert_eq!(of("answers-portals"), Some(100.0));
        assert_eq!(of("answers-there"), Some(50.0));
        assert_eq!(of("answers-calls-p95"), Some(60.0));
        assert_eq!(of("answers-calls-failed"), Some(50.0));
        assert_eq!(b.breakdowns[0].slices[0].label, "CRM: list_deals");
        let rows = b.table.unwrap().rows;
        assert_eq!(rows[0].0, "CRM");
        assert_eq!(rows[0].1[3..], [Some(2.0), Some(60.0), Some(1.0)]);
        assert_eq!(rows[1].1[..3], [None, None, Some(0.0)]);
    }

    #[test]
    fn jobs_are_named_with_their_portal() {
        let w = fortnight();
        let list = vec![
            did("crm", JOB_ERRORS[0], 3, 0.0, false),
            did("crm", JOB_ERRORS[0], 14, 0.0, false),
            did("hr", JOB_ERRORS[1], 5, 0.0, false),
        ];
        let b = background_board(&[list, vec![]], &w);
        let of = |k| value(&b.tiles, k);
        assert_eq!(of("background-failed"), Some(3.0));
        assert_eq!(of("background-failing"), Some(2.0));
        assert_eq!(of("background-today"), Some(1.0));
        let row = &b.table.unwrap().rows[0];
        assert_eq!(row.0, "CRM: nightly.sweep");
        assert_eq!(row.1, [Some(2.0), Some(1.0), Some(0.5)]);
        assert_eq!(b.trends[0].series[1].values.iter().sum::<f64>(), 1.0);
    }

    #[test]
    fn missing_keys_are_the_newest_count() {
        let w = fortnight();
        let at = |day, missing| {
            let v = [("keys", 4.0), ("set", 4.0 - missing), ("missing", missing)];
            reading(noon(day), &v, &[("api / production", &v)])
        };
        let b = keys_board(&[vec![at(2, 3.0), at(14, 1.0)], vec![at(1, 4.0)]], &w);
        let first = &b.tiles[0];
        assert_eq!((first.value, first.previous), (Some(1.0), Some(4.0)));
        assert_eq!(value(&b.tiles, "keys-set"), Some(75.0));
        assert_eq!(b.breakdowns[0].slices[0].value, 1.0);
    }
}
