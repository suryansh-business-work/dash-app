//! Support, people, staff targets, policies and website forms (departments.rs).

use crate::business::{Board, band_slices, day_span, top_slices};
use crate::departments::{
    average, count, down, grouped, line, made, or, parts, sums, table, trend, up,
};
use crate::facts::{self, Fact};
use crate::period::{DAY_MS, Window, day_key, day_start, rate, round1};
use crate::store::{self, EVENTS, int, s};
use crate::visit::clean_path;
use crate::worktime::words;
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const MOST_SLICES: usize = 8;
const HOUR: f64 = 3_600_000.0;
const NOBODY: &str = "Nobody yet";
const NO_DEPARTMENT: &str = "No department";

// ---- Support ----

fn first_reply(f: &Fact) -> Option<f64> {
    let took = f.instant("firstResponseAt")? - f.created?;
    (took >= 0).then_some(took as f64)
}

fn days_to_solve(f: &Fact) -> Option<f64> {
    let took = f.instant("resolvedAt")? - f.created?;
    (took >= 0).then_some(took as f64 / DAY_MS as f64)
}

/// Whether the first reply came in time; None while that is still open, or when no time was promised.
fn in_time(f: &Fact, now: i64) -> Option<bool> {
    let due = f.instant("firstResponseDue")?;
    match f.instant("firstResponseAt") {
        Some(at) => Some(at <= due),
        None => (due < now).then_some(false),
    }
}

/// What one list of tickets says: first reply, replies in time, days to solve, opened again, rating.
fn service<'a>(list: impl Iterator<Item = &'a Fact> + Clone, now: i64) -> [Option<f64>; 5] {
    let timed: Vec<bool> = list.clone().filter_map(|f| in_time(f, now)).collect();
    let again = list
        .clone()
        .filter(|f| f.num("reopenCount").is_some_and(|n| n > 0.0));
    let rated = list.clone().filter_map(|f| f.num("rating"));
    [
        average(list.clone().filter_map(first_reply)),
        rate(count(&timed, |x| *x), timed.len() as f64),
        average(list.clone().filter_map(days_to_solve)),
        rate(again.count() as f64, list.count() as f64),
        average(rated.filter(|n| *n > 0.0)),
    ]
}

fn support_board(tickets: &[Fact], before: &[Fact], open: f64, w: &Window, now: i64) -> Board {
    let both = [service(tickets.iter(), now), service(before.iter(), now)];
    let nth = |i: usize| both.map(|s| s[i]);
    let tiles = vec![
        up(
            "support-tickets",
            "New tickets",
            "number",
            [tickets, before].map(|l| Some(l.len() as f64)),
            "By the day they came in",
        ),
        down(
            "support-open",
            "Open now",
            "number",
            [Some(open), None],
            "Open or waiting for the customer, as of now",
        ),
        down(
            "support-first-reply",
            "First reply after",
            "duration",
            nth(0),
            "On average, from the ticket to the first answer",
        ),
        up(
            "support-in-time",
            "First reply in time",
            "percent",
            nth(1),
            "Of the tickets with a promised time that has passed or was met",
        ),
        down(
            "support-solve-days",
            "Solved after",
            "days",
            nth(2),
            "On average, of the tickets that are solved",
        ),
        down(
            "support-reopened",
            "Opened again",
            "percent",
            nth(3),
            "Tickets that came back after they were solved",
        ),
        up(
            "support-rating",
            "Rating",
            "number",
            nth(4),
            "What customers gave, on average",
        ),
    ];
    let hours: Vec<f64> = tickets
        .iter()
        .filter_map(first_reply)
        .map(|t| t / HOUR)
        .collect();
    let bands = [
        ("1h", "Within an hour", 0.0),
        ("4h", "1 to 4 hours", 1.0),
        ("24h", "4 to 24 hours", 4.0),
        ("later", "Later", 24.0),
    ];
    let mut waits = band_slices(&hours, &bands);
    waits.push(crate::business::Slice {
        key: "none".into(),
        label: "No reply yet".into(),
        value: (tickets.len() - hours.len()) as f64,
    });
    let came = tickets.iter().filter_map(|f| Some((f.created?, 1.0)));
    let solved = tickets
        .iter()
        .filter_map(|f| Some((f.instant("resolvedAt")?, 1.0)));
    let days = vec![
        line("new", "New", came, w),
        line("solved", "Solved", solved, w),
    ];
    Board {
        tiles,
        trends: vec![trend(
            "support-day",
            "New tickets, and those of them that were solved",
            "number",
            days,
            w,
        )],
        breakdowns: vec![parts(
            "support-reply-bands",
            "How soon the first reply came",
            "number",
            waits,
        )],
        table: table(
            "By agent",
            &[
                ("Tickets", "number"),
                ("First reply after", "duration"),
                ("In time", "percent"),
                ("Solved after", "days"),
                ("Opened again", "percent"),
                ("Rating", "number"),
            ],
            grouped(tickets, |f| or(f.text("assignee"), NOBODY)),
            |l| {
                let mut row = vec![Some(l.len() as f64)];
                row.extend(service(l.iter().copied(), now));
                row
            },
        ),
    }
}

pub async fn support(
    db: &Database,
    org: &str,
    w: &Window,
    now: i64,
) -> Result<Board, mongodb::error::Error> {
    let [tickets, before] = made(db, org, facts::TICKETS, w).await?;
    let waiting = doc! { "v.status": { "$in": ["open", "waiting-on-customer"] } };
    let open = facts::all(db, org, facts::TICKETS, waiting).await?;
    Ok(support_board(&tickets, &before, open.len() as f64, w, now))
}

// ---- People ----

/// The day somebody began, and the day they left. One whose first day HR never gave was always there.
fn stay(f: &Fact, offset: i64) -> (String, Option<String>) {
    let left = match f.text("exitDate") {
        "" if f.text("status") == "exited" => f.first(&["exited"]).map(|at| day_key(at, offset)),
        "" => None,
        day => Some(day.to_owned()),
    };
    (f.text("joinDate").to_owned(), left)
}

/// Who was there at the end of `day`.
fn there(f: &Fact, day: &str, offset: i64) -> bool {
    let (began, left) = stay(f, offset);
    began.as_str() <= day && left.is_none_or(|l| l.as_str() > day)
}

struct Moves {
    people: f64,
    joined: f64,
    left: f64,
    /// Who left, of the average number of people, %.
    rate: Option<f64>,
}

fn moves<'a>(
    list: impl Iterator<Item = &'a Fact> + Clone,
    (first, last): &(String, String),
    offset: i64,
) -> Moves {
    let before = day_start(first, 0).map_or(String::new(), |at| day_key(at - DAY_MS, 0));
    let at = |day: &str| list.clone().filter(|f| there(f, day, offset)).count() as f64;
    let inside = |day: &str| day >= first.as_str() && day <= last.as_str();
    let joined = list.clone().filter(|f| inside(f.text("joinDate"))).count();
    let left = list
        .clone()
        .filter(|f| stay(f, offset).1.is_some_and(|d| inside(&d)))
        .count() as f64;
    let people = at(last);
    Moves {
        people,
        joined: joined as f64,
        left,
        rate: rate(left, f64::midpoint(at(&before), people)),
    }
}

fn people_board(all: &[Fact], w: &Window) -> Board {
    let spans =
        [(w.from, w.to), (w.prev_from, w.prev_to)].map(|(from, to)| day_span(from, to, w.offset));
    let both = spans
        .each_ref()
        .map(|span| moves(all.iter(), span, w.offset));
    let of = |f: fn(&Moves) -> f64| both.each_ref().map(|m| Some(f(m)));
    let last = spans[0].1.as_str();
    let a_year = both
        .each_ref()
        .map(|m| m.rate.map(|r| round1(r * 365.0 / w.days.max(1) as f64)));
    let at = |day: &str| day_start(day, w.offset).map(|at| (at, 1.0));
    let joined = all.iter().filter_map(|f| at(f.text("joinDate")));
    let left = all.iter().filter_map(|f| at(&stay(f, w.offset).1?));
    let days = vec![
        line("joined", "Joined", joined, w),
        line("left", "Left", left, w),
    ];
    let gone = all.iter().filter(|f| {
        let day = stay(f, w.offset).1;
        day.is_some_and(|d| d >= spans[0].0 && d.as_str() <= last)
    });
    let why = sums(gone, |f| (or(f.text("exitType"), "not-given"), 1.0));
    let here = sums(all.iter().filter(|f| there(f, last, w.offset)), |f| {
        (or(f.text("department"), NO_DEPARTMENT), 1.0)
    });
    Board {
        tiles: vec![
            up(
                "people-headcount",
                "People",
                "number",
                of(|m| m.people),
                "At the end of the period",
            ),
            up(
                "people-joined",
                "Joined",
                "number",
                of(|m| m.joined),
                "By their first day",
            ),
            down(
                "people-left",
                "Left",
                "number",
                of(|m| m.left),
                "By their last day",
            ),
            down(
                "people-attrition",
                "Attrition",
                "percent",
                both.each_ref().map(|m| m.rate),
                "Who left, of the average number of people in the period",
            ),
            down(
                "people-attrition-year",
                "Attrition in a year",
                "percent",
                a_year,
                "If it went on like this for a whole year",
            ),
            down(
                "people-on-notice",
                "On notice",
                "number",
                [Some(count(all, |f| f.text("status") == "on-notice")), None],
                "Working their last weeks, as of now",
            ),
        ],
        trends: vec![trend("people-day", "Joined and left", "number", days, w)],
        breakdowns: vec![
            parts(
                "people-departments",
                "People by department",
                "number",
                top_slices(here, MOST_SLICES, str::to_owned),
            ),
            parts(
                "people-exits",
                "Why people left",
                "number",
                top_slices(why, MOST_SLICES, words),
            ),
        ],
        table: table(
            "By department",
            &[
                ("People", "number"),
                ("Joined", "number"),
                ("Left", "number"),
                ("Attrition", "percent"),
            ],
            grouped(all, |f| or(f.text("department"), NO_DEPARTMENT)),
            |l| {
                let m = moves(l.iter().copied(), &spans[0], w.offset);
                vec![Some(m.people), Some(m.joined), Some(m.left), m.rate]
            },
        ),
    }
}

pub async fn people(db: &Database, org: &str, w: &Window) -> Result<Board, mongodb::error::Error> {
    let all = facts::all(db, org, facts::EMPLOYEES, doc! {}).await?;
    Ok(people_board(&all, w))
}

// ---- Staff targets ----

fn done(f: &Fact) -> Option<f64> {
    f.num("completionPercent")
        .filter(|_| f.text("status") == "reviewed")
}

/// What a list of targets says: how far people came, who reached theirs, who reported, who missed the day.
fn results(list: &[&Fact]) -> [Option<f64>; 4] {
    let far: Vec<f64> = list.iter().filter_map(|f| done(f)).collect();
    let told = count(list, |f| {
        matches!(f.text("status"), "submitted" | "reviewed")
    });
    [
        average(far.iter().copied()),
        rate(count(&far, |n| *n >= 100.0), far.len() as f64),
        rate(told, list.len() as f64),
        Some(count(list, |f| f.text("status") == "missed")),
    ]
}

fn staff_board(all: &[Fact], employees: &[Fact], w: &Window, today: &str) -> Board {
    let spans =
        [(w.from, w.to), (w.prev_from, w.prev_to)].map(|(from, to)| day_span(from, to, w.offset));
    // A month belongs to the period its first day is in, so that no target counts in two periods.
    let of_span = spans.each_ref().map(|(first, last)| {
        let begins = |f: &Fact| format!("{}-01", f.text("month"));
        all.iter()
            .filter(|f| begins(f) >= *first && begins(f) <= *last)
            .collect::<Vec<&Fact>>()
    });
    let both = of_span.each_ref().map(|l| results(l));
    let nth = |i: usize| both.map(|r| r[i]);
    let teams: HashMap<&str, &str> = employees
        .iter()
        .filter(|f| !f.person.is_empty())
        .map(|f| (f.person.as_str(), f.text("department")))
        .collect();
    let team = |f: &Fact| {
        let of = teams.get(f.person.as_str()).copied().unwrap_or_default();
        or(of, NO_DEPARTMENT)
    };
    let statuses = sums(of_span[0].iter().copied(), |f| {
        (f.text("status").to_owned(), 1.0)
    });
    let mut months = grouped(all.iter().filter(|f| f.text("month") <= &today[..7]), |f| {
        f.text("month").to_owned()
    });
    while months.len() > 6 {
        months.pop_first();
    }
    let months = months
        .into_iter()
        .filter_map(|(month, l)| {
            Some(crate::business::Slice {
                value: results(&l)[0]?,
                label: portal_engine::calendar::month_name(&month),
                key: month,
            })
        })
        .collect();
    Board {
        tiles: vec![
            up(
                "staff-targets",
                "Targets",
                "number",
                of_span.each_ref().map(|l| Some(l.len() as f64)),
                "Of the months that began in the period",
            ),
            up(
                "staff-achieved",
                "Achieved",
                "percent",
                nth(0),
                "On average, of the targets that were reviewed",
            ),
            up(
                "staff-met",
                "Reached in full",
                "percent",
                nth(1),
                "Of the targets that were reviewed",
            ),
            up(
                "staff-reported",
                "Reported",
                "percent",
                nth(2),
                "Targets people said how they did on",
            ),
            down(
                "staff-missed",
                "Not reported in time",
                "number",
                nth(3),
                "Targets nobody reported on by their day",
            ),
        ],
        trends: Vec::new(),
        breakdowns: vec![
            parts(
                "staff-months",
                "Achieved on average, the last six months",
                "percent",
                months,
            ),
            parts(
                "staff-states",
                "Targets by state",
                "number",
                top_slices(statuses, MOST_SLICES, words),
            ),
        ],
        table: table(
            "By department",
            &[
                ("Targets", "number"),
                ("Achieved", "percent"),
                ("Reached in full", "percent"),
                ("Reported", "percent"),
                ("Not reported in time", "number"),
            ],
            grouped(of_span[0].iter().copied(), team),
            |l| {
                let mut row = vec![Some(l.len() as f64)];
                row.extend(results(l));
                row
            },
        ),
    }
}

pub async fn staff(
    db: &Database,
    org: &str,
    w: &Window,
    now: i64,
) -> Result<Board, mongodb::error::Error> {
    let all = facts::all(db, org, facts::STAFF_TARGETS, doc! {}).await?;
    let employees = facts::all(db, org, facts::EMPLOYEES, doc! {}).await?;
    Ok(staff_board(&all, &employees, w, &day_key(now, w.offset)))
}

// ---- Legal ----

/// What is known of the acceptances of one policy.
#[derive(Default)]
struct Accepted<'a> {
    /// Everybody who ever accepted any wording of it.
    ever: HashSet<&'a str>,
    /// Those who accepted the wording it has now.
    current: HashSet<&'a str>,
    /// Acceptances in the period.
    period: f64,
}

fn legal_board(policies: &[Fact], acceptances: &[Fact], w: &Window) -> Board {
    let hash: HashMap<&str, &str> = policies
        .iter()
        .map(|p| (p.id.as_str(), p.text("contentHash")))
        .collect();
    let at = |f: &Fact| f.instant("acceptedAt").or(f.created);
    let mut of: HashMap<&str, Accepted<'_>> = HashMap::new();
    for a in acceptances {
        let one = of.entry(a.text("policy")).or_default();
        one.ever.insert(&a.person);
        let wording = a.text("contentHash");
        if !wording.is_empty() && hash.get(a.text("policy")) == Some(&wording) {
            one.current.insert(&a.person);
        }
        if at(a).is_some_and(|at| (w.from..w.to).contains(&at)) {
            one.period += 1.0;
        }
    }
    let asks: Vec<&Fact> = policies
        .iter()
        .filter(|p| p.yes("requiresAcceptance") && p.text("status") == "published")
        .collect();
    let none = Accepted::default();
    let accepted = |p: &Fact| of.get(p.id.as_str()).unwrap_or(&none);
    let sum = |f: &dyn Fn(&Fact) -> f64| asks.iter().map(|p| f(p)).sum::<f64>();
    let ever = sum(&|p| accepted(p).ever.len() as f64);
    let current = sum(&|p| accepted(p).current.len() as f64);
    // Legal tells how many people it told about a wording: that says how many it asked.
    let told = |p: &Fact| {
        let same = !p.text("contentHash").is_empty()
            && p.text("lastNotifiedHash") == p.text("contentHash");
        p.num("lastNotifiedCount").filter(|n| same && *n > 0.0)
    };
    let of_told = |p: &Fact| {
        let n = told(p)?;
        rate((accepted(p).current.len() as f64).min(n), n)
    };
    let in_span = |(from, to): (i64, i64)| {
        Some(count(acceptances, |a| {
            at(a).is_some_and(|at| (from..to).contains(&at))
        }))
    };
    let days = acceptances.iter().filter_map(|a| Some((at(a)?, 1.0)));
    let rows: BTreeMap<String, Vec<&Fact>> =
        grouped(asks.iter().copied(), |p| or(p.text("title"), "No title"));
    Board {
        tiles: vec![
            up(
                "legal-acceptances",
                "Acceptances",
                "number",
                [in_span((w.from, w.to)), in_span((w.prev_from, w.prev_to))],
                "Of every policy, by the day they were given",
            ),
            up(
                "legal-current",
                "Accepted the wording of now",
                "percent",
                [rate(current, ever), None],
                "Of everybody who ever accepted that policy, over every published policy that asks for it",
            ),
            down(
                "legal-outdated",
                "Accepted only an older wording",
                "number",
                [Some(ever - current), None],
                "People who have to accept again, counted per policy",
            ),
            down(
                "legal-unanswered",
                "Policies nobody accepted",
                "number",
                [Some(count(&asks, |p| accepted(p).current.is_empty())), None],
                "Published policies that ask for it, in the wording of now",
            ),
        ],
        trends: vec![trend(
            "legal-day",
            "Acceptances",
            "number",
            vec![line("accepted", "Accepted", days, w)],
            w,
        )],
        breakdowns: Vec::new(),
        table: table(
            "By policy",
            &[
                ("Accepted the wording of now", "number"),
                ("Of everybody who accepted it before", "percent"),
                ("Of the people told about it", "percent"),
                ("People told", "number"),
                ("Accepted in the period", "number"),
            ],
            rows,
            |l| {
                let p = l[0];
                let a = accepted(p);
                let current = a.current.len() as f64;
                vec![
                    Some(current),
                    rate(current, a.ever.len() as f64),
                    of_told(p),
                    told(p),
                    Some(a.period),
                ]
            },
        ),
    }
}

pub async fn legal(db: &Database, org: &str, w: &Window) -> Result<Board, mongodb::error::Error> {
    let policies = facts::all(db, org, facts::POLICIES, doc! {}).await?;
    let acceptances = facts::all(db, org, facts::ACCEPTANCES, doc! {}).await?;
    Ok(legal_board(&policies, &acceptances, w))
}

// ---- Website forms ----

/// The page a form was sent from, as the tracker names pages: without the site, the query and a last slash.
fn page_of(f: &Fact) -> String {
    let path = clean_path(f.text("pageUrl"));
    let path = path.trim_end_matches('/');
    match (f.text("pageUrl"), path) {
        ("", _) => String::new(),
        (_, "") => "/".into(),
        (_, p) => p.to_owned(),
    }
}

/// Who saw the pages with a form in one period: each page's people, and the people over all of them.
#[derive(Default)]
struct Seen {
    pages: HashMap<String, f64>,
    people: f64,
}

async fn seen(
    db: &Database,
    org: &str,
    pages: &BTreeSet<String>,
    (from, to): (i64, i64),
) -> Result<Seen, mongodb::error::Error> {
    let written: Vec<String> = pages
        .iter()
        .flat_map(|p| [p.clone(), format!("{}/", p.trim_end_matches('/'))])
        .collect();
    let f = doc! {
        "orgId": org, "eventName": "screen_view", "path": { "$in": written },
        "occurredAt": { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) },
    };
    let page = doc! { "$cond": [{ "$eq": ["$path", "/"] }, "/", { "$rtrim": { "input": "$path", "chars": "/" } }] };
    let rows: Vec<Document> = store::coll(db, EVENTS)
        .aggregate([
            doc! { "$match": f },
            doc! { "$group": { "_id": { "page": page, "device": "$deviceId" } } },
            doc! { "$facet": {
                "pages": [{ "$group": { "_id": "$_id.page", "n": { "$sum": 1_i64 } } }],
                "people": [{ "$group": { "_id": "$_id.device" } }, { "$count": "n" }],
            } },
        ])
        .await?
        .try_collect()
        .await?;
    let Some(d) = rows.first() else {
        return Ok(Seen::default());
    };
    let list = |key: &str| {
        let rows = d.get_array(key).into_iter().flatten();
        rows.filter_map(|b| b.as_document().cloned())
            .collect::<Vec<Document>>()
    };
    Ok(Seen {
        pages: list("pages")
            .iter()
            .map(|p| (s(p, "_id"), int(p, "n") as f64))
            .collect(),
        people: list("people").first().map_or(0.0, |p| int(p, "n") as f64),
    })
}

/// Forms sent of the people who saw the page: several from one person never make it more than all of them.
fn conversion(sent: f64, people: f64) -> Option<f64> {
    rate(sent.min(people), people)
}

fn is_spam(f: &Fact) -> bool {
    f.text("status") == "spam"
}

fn forms_board(sent: [&[Fact]; 2], seen: [&Seen; 2], w: &Window) -> Board {
    let real = sent.map(|l| l.iter().filter(|f| !is_spam(f)).collect::<Vec<&Fact>>());
    let on_pages = real
        .each_ref()
        .map(|l| count(l, |f| !page_of(f).is_empty()));
    let kinds = sums(real[0].iter().copied(), |f| {
        (f.text("formType").to_owned(), 1.0)
    });
    let came = real[0].iter().filter_map(|f| Some((f.created?, 1.0)));
    let at_page = real[0].iter().copied().filter(|f| !page_of(f).is_empty());
    Board {
        tiles: vec![
            up(
                "forms-sent",
                "Forms sent",
                "number",
                real.each_ref().map(|l| Some(l.len() as f64)),
                "Without spam",
            ),
            up(
                "forms-people",
                "People who saw a form",
                "number",
                seen.map(|s| Some(s.people)),
                "Visitors of the pages forms were sent from",
            ),
            up(
                "forms-rate",
                "Sent it",
                "percent",
                [0, 1].map(|i| conversion(on_pages[i], seen[i].people)),
                "Forms sent, of the people who saw the page",
            ),
            down(
                "forms-spam",
                "Spam",
                "percent",
                sent.map(|l| rate(count(l, is_spam), l.len() as f64)),
                "Of everything that was sent",
            ),
            down(
                "forms-waiting",
                "Not looked at",
                "number",
                [Some(count(&real[0], |f| f.text("status") == "new")), None],
                "Sent in the period and still new",
            ),
        ],
        trends: vec![trend(
            "forms-day",
            "Forms sent",
            "number",
            vec![line("sent", "Sent", came, w)],
            w,
        )],
        breakdowns: vec![parts(
            "forms-kinds",
            "By form",
            "number",
            top_slices(kinds, MOST_SLICES, words),
        )],
        table: table(
            "By page",
            &[
                ("Sent", "number"),
                ("People who saw it", "number"),
                ("Sent it", "percent"),
            ],
            grouped(at_page, page_of),
            |l| {
                let n = l.len() as f64;
                let people = seen[0].pages.get(&page_of(l[0])).copied();
                vec![
                    Some(n),
                    Some(people.unwrap_or(0.0)),
                    people.and_then(|p| conversion(n, p)),
                ]
            },
        ),
    }
}

pub async fn forms(db: &Database, org: &str, w: &Window) -> Result<Board, mongodb::error::Error> {
    let [now, before] = made(db, org, facts::FORMS, w).await?;
    let pages: BTreeSet<String> = now
        .iter()
        .chain(&before)
        .map(page_of)
        .filter(|p| !p.is_empty())
        .collect();
    let seen_now = seen(db, org, &pages, (w.from, w.to)).await?;
    let seen_before = seen(db, org, &pages, (w.prev_from, w.prev_to)).await?;
    Ok(forms_board([&now, &before], [&seen_now, &seen_before], w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fact, fortnight, noon, value};
    use serde_json::{Value, json};

    fn row(values: &[f64]) -> Vec<Option<f64>> {
        values.iter().copied().map(Some).collect()
    }

    #[test]
    fn measures_each_agents_first_reply() {
        let w = fortnight();
        let ticket = |v: Value| fact(2, v);
        let list = [
            ticket(
                json!({ "assignee": "asha@acme.com", "status": "resolved", "firstResponseAt": "2026-12-02T13:00:00Z", "firstResponseDue": "2026-12-02T14:00:00Z", "resolvedAt": "2026-12-04T12:00:00Z", "rating": 5, "reopenCount": 1 }),
            ),
            ticket(
                json!({ "assignee": "asha@acme.com", "status": "open", "firstResponseAt": "2026-12-02T15:00:00Z", "firstResponseDue": "2026-12-02T14:00:00Z" }),
            ),
            ticket(json!({ "status": "open", "firstResponseDue": "2026-12-03T12:00:00Z" })),
            ticket(json!({ "status": "open", "firstResponseDue": "2026-12-30T12:00:00Z" })),
        ];
        let b = support_board(&list, &[], 3.0, &w, noon(14));
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(of("support-first-reply"), Some(2.0 * HOUR));
        assert_eq!(
            of("support-in-time"),
            Some(33.3),
            "one still has time and is not counted"
        );
        assert_eq!(of("support-solve-days"), Some(2.0));
        assert_eq!(of("support-reopened"), Some(25.0));
        assert_eq!(of("support-rating"), Some(5.0));
        let t = b.table.unwrap();
        assert_eq!(t.rows[1].0, "asha@acme.com");
        assert_eq!(t.rows[0].0, NOBODY);
        assert_eq!(t.rows[0].1[1], None, "nobody answered: no time");
        let waits: Vec<f64> = b.breakdowns[0].slices.iter().map(|s| s.value).collect();
        assert_eq!(waits, [0.0, 2.0, 0.0, 0.0, 2.0]);
    }

    #[test]
    fn counts_who_came_and_who_left() {
        let w = fortnight();
        let one = |department: &str, joined: &str, left: &str, status: &str| {
            let v = json!({ "department": department, "joinDate": joined, "exitDate": left, "status": status, "exitType": "resigned" });
            fact(1, v)
        };
        let mut unsaid = one("Sales", "2025-01-01", "", "exited");
        unsaid.reached.insert("exited".into(), noon(9));
        let all = [
            one("Sales", "2025-01-01", "", "active"),
            one("Sales", "2025-01-01", "2026-12-05", "exited"),
            unsaid,
            one("", "2026-12-03", "", "on-notice"),
            one("Sales", "2027-01-01", "", "onboarding"),
            one("Sales", "2020-01-01", "2024-01-01", "exited"),
        ];
        let b = people_board(&all, &w);
        let got: Vec<Option<f64>> = b.tiles.iter().map(|t| t.value).collect();
        // Three before, two after: two left of 2.5.
        assert_eq!(got, row(&[2.0, 1.0, 2.0, 80.0, 2085.7, 1.0]));
        let t = b.table.unwrap();
        assert_eq!(
            t.rows.iter().find(|r| r.0 == "Sales").unwrap().1,
            row(&[1.0, 0.0, 2.0, 100.0])
        );
        assert_eq!(b.breakdowns[1].slices[0].label, "Resigned");
        assert_eq!(b.trends[0].series[1].values.iter().sum::<f64>(), 2.0);
    }

    #[test]
    fn compares_teams_by_what_they_achieved() {
        let w = fortnight();
        let target = |person: &str, month: &str, status: &str, percent: Value| Fact {
            person: person.into(),
            ..fact(
                1,
                json!({ "month": month, "status": status, "completionPercent": percent }),
            )
        };
        let all = [
            target("a", "2026-12", "reviewed", json!(120)),
            target("b", "2026-12", "reviewed", json!(60)),
            target("b", "2026-12", "missed", Value::Null),
            target("c", "2026-12", "submitted", json!(90)),
            target("a", "2026-11", "reviewed", json!(50)),
        ];
        let staff = |person: &str, department: &str| Fact {
            person: person.into(),
            ..fact(1, json!({ "department": department }))
        };
        let employees = [staff("a", "Sales"), staff("b", "Tech")];
        let b = staff_board(&all, &employees, &w, "2026-12-14");
        let got: Vec<Option<f64>> = b.tiles.iter().map(|t| t.value).collect();
        assert_eq!(got, row(&[4.0, 90.0, 50.0, 75.0, 1.0]));
        let t = b.table.unwrap();
        assert_eq!(
            t.rows[0],
            ("Tech".into(), row(&[2.0, 60.0, 0.0, 50.0, 1.0]))
        );
        assert_eq!(
            t.rows.iter().find(|r| r.0 == NO_DEPARTMENT).unwrap().1[1],
            None
        );
        let months: Vec<(&str, f64)> = b.breakdowns[0]
            .slices
            .iter()
            .map(|s| (s.key.as_str(), s.value))
            .collect();
        assert_eq!(months, [("2026-11", 50.0), ("2026-12", 90.0)]);
    }

    #[test]
    fn rates_a_policy_by_its_wording_of_now() {
        let w = fortnight();
        let policy = |id: &str, v: Value| Fact {
            id: id.into(),
            ..fact(1, v)
        };
        let yes = |person: &str, policy: &str, hash: &str| Fact {
            person: person.into(),
            ..fact(
                2,
                json!({ "policy": policy, "contentHash": hash, "acceptedAt": "2026-12-02T12:00:00Z" }),
            )
        };
        let policies = [
            policy(
                "p1",
                json!({ "title": "Privacy", "status": "published", "requiresAcceptance": true, "contentHash": "new", "lastNotifiedHash": "new", "lastNotifiedCount": 4 }),
            ),
            policy(
                "p2",
                json!({ "title": "Terms", "status": "published", "requiresAcceptance": true, "contentHash": "t", "lastNotifiedHash": "old", "lastNotifiedCount": 9 }),
            ),
            policy(
                "p3",
                json!({ "title": "Notes", "status": "draft", "requiresAcceptance": true, "contentHash": "n" }),
            ),
        ];
        let given = [
            yes("a", "p1", "old"),
            yes("a", "p1", "new"),
            yes("b", "p1", "old"),
            yes("c", "p1", "old"),
            yes("a", "gone", "x"),
        ];
        let b = legal_board(&policies, &given, &w);
        let got: Vec<Option<f64>> = b.tiles.iter().map(|t| t.value).collect();
        assert_eq!(got, row(&[5.0, 33.3, 2.0, 1.0]));
        let t = b.table.unwrap();
        assert_eq!(
            t.rows[0],
            ("Privacy".into(), row(&[1.0, 33.3, 25.0, 4.0, 4.0]))
        );
        assert_eq!(
            t.rows[1].1[1..4],
            [None, None, None],
            "nobody accepted it, and who was told was told of another wording"
        );
        assert_eq!(t.rows.len(), 2, "a draft asks nobody");
    }

    #[test]
    fn says_how_many_who_saw_a_form_sent_it() {
        let w = fortnight();
        let sent = |url: &str, status: &str| {
            fact(
                2,
                json!({ "pageUrl": url, "status": status, "formType": "contact-us" }),
            )
        };
        let list = [
            sent("https://acme.example/contact/?utm_source=x", "new"),
            sent("https://acme.example/contact", "resolved"),
            sent("https://acme.example/", "new"),
            sent("https://acme.example/contact", "spam"),
            sent("", "new"),
        ];
        let pages = HashMap::from([("/contact".to_owned(), 8.0)]);
        let seen = Seen { pages, people: 8.0 };
        let b = forms_board([&list, &[]], [&seen, &Seen::default()], &w);
        let got: Vec<Option<f64>> = b.tiles.iter().map(|t| t.value).collect();
        assert_eq!(got, row(&[4.0, 8.0, 37.5, 20.0, 3.0]));
        let t = b.table.unwrap();
        assert_eq!(t.rows[0], ("/contact".into(), row(&[2.0, 8.0, 25.0])));
        assert_eq!(
            t.rows[1],
            ("/".into(), vec![Some(1.0), Some(0.0), None]),
            "nobody was seen there"
        );
        assert_eq!(conversion(9.0, 3.0), Some(100.0));
        assert_eq!(b.breakdowns[0].slices[0].label, "Contact us");
    }
}
