//! Reading a dashboard: the records or events a period needs, handed to the arithmetic in `business.rs` and
//! `product.rs`. The pages, the alerts and the scheduled mails all read their numbers here, so a figure in a mail is
//! the figure on the page it links to.

use crate::business::{self, Board, Cost, Member, Payment, Run, Tile, tile};
use crate::departments;
use crate::habits;
use crate::period::{DAY_MS, Window, day_key, parse_instant};
use crate::product::{self, Ev};
use crate::settings;
use crate::store::{self, EVENTS, Narrow};
use crate::worktime;
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// The dashboards, as alerts and mails name them.
pub const AREAS: [(&str, &str); 26] = [
    ("product", "Product"),
    ("growth", "Growth"),
    ("revenue", "Revenue"),
    ("costs", "Costs"),
    ("testing", "Testing"),
    (WORK, "Time tracker"),
    ("payments", "Payments health"),
    ("payouts", "Payouts"),
    ("support", "Support"),
    ("people", "People"),
    ("staff", "Staff targets"),
    ("legal", "Legal"),
    ("forms", "Website forms"),
    ("links", "Links and coupons"),
    ("money", "Where the money goes"),
    ("customers", "Customers"),
    ("messages", "Messages and costs"),
    ("campaigns", "Campaigns"),
    ("content", "Content"),
    (crate::installs::AREA, "App downloads"),
    (crate::dept_tests::AREA, "Manual tests"),
    (crate::dept_quality::RUNS, "Automated tests"),
    (crate::dept_social::AREA, "Social accounts"),
    (crate::dept_tech::ERRORS, "Errors by release"),
    (crate::dept_tech::SAFETY, "Trust and safety"),
    (crate::dept_files::AREA, "Stored files"),
];
/// The dashboard of everybody's working time: only owners and admins open it.
pub const WORK: &str = "tracker";

pub fn area_label(area: &str) -> &str {
    AREAS
        .iter()
        .find(|(k, _)| *k == area)
        .map_or(area, |(_, l)| l)
}

/// The most records a dashboard reads from one module.
const MAX_RECORDS: i64 = 50_000;
/// The event a person's sign-up is recorded as, and the one a purchase is.
pub const SIGN_UP: &str = "sign_up";
pub const PURCHASE: &str = "purchase";

/// The live records of a module, their values only.
pub async fn values_of(
    db: &Database,
    org: &str,
    module: &str,
    filter: Document,
) -> Result<Vec<Map<String, Value>>, mongodb::error::Error> {
    let mut f = doc! { "orgId": org, "deletedAt": Bson::Null };
    f.extend(filter);
    let rows: Vec<Document> = db
        .collection::<Document>(module)
        .find(f)
        .projection(doc! { "values": 1 })
        .limit(MAX_RECORDS)
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .map(|d| match d.get("values") {
            Some(Bson::Document(v)) => match Bson::Document(v.clone()).into_relaxed_extjson() {
                Value::Object(m) => m,
                _ => Map::new(),
            },
            _ => Map::new(),
        })
        .collect())
}

pub fn text(v: &Map<String, Value>, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

pub fn num(v: &Map<String, Value>, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64)
}

pub fn payment_of(v: &Map<String, Value>) -> Payment {
    Payment {
        reference: text(v, "reference"),
        customer: text(v, "customer"),
        amount: num(v, "amount").unwrap_or(0.0),
        status: text(v, "status"),
        refunded_amount: num(v, "refundedAmount").unwrap_or(0.0),
        method: text(v, "method"),
        category: text(v, "category"),
        paid_on: text(v, "paidOn"),
        refunded_on: text(v, "refundedOn"),
    }
}

pub fn cost_of(v: &Map<String, Value>) -> Cost {
    Cost {
        provider: text(v, "provider"),
        category: Some(text(v, "category"))
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "other".into()),
        model: text(v, "model"),
        amount: num(v, "amount").unwrap_or(0.0),
        units: num(v, "units").unwrap_or(0.0),
        date: text(v, "date"),
    }
}

pub fn run_of(v: &Map<String, Value>) -> Run {
    Run {
        name: text(v, "name"),
        suite: text(v, "suite"),
        status: text(v, "status"),
        branch: text(v, "branch"),
        started: parse_instant(&text(v, "startedAt")).unwrap_or(0),
        duration_s: num(v, "durationSeconds"),
        tests: num(v, "tests").unwrap_or(0.0),
        passed: num(v, "testsPassed").unwrap_or(0.0),
        failed: num(v, "testsFailed").unwrap_or(0.0),
        skipped: num(v, "testsSkipped").unwrap_or(0.0),
        suites_failed: num(v, "suitesFailed").unwrap_or(0.0),
        coverage: num(v, "lineCoverage"),
        requests: num(v, "requests").unwrap_or(0.0),
        error_rate: num(v, "errorRate"),
        p95: num(v, "p95Ms"),
        throughput: num(v, "throughput"),
    }
}

/// Both periods' calendar days, as ranges on date fields: a record is read when any of `fields` is in either period
/// (a year may lie between the two).
fn date_ranges(fields: &[&str], w: &Window) -> Document {
    let spans = [(w.from, w.to), (w.prev_from, w.prev_to)].map(|(from, to)| {
        let (first, last) = business::day_span(from, to, w.offset);
        doc! { "$gte": first, "$lte": last }
    });
    let mut or = Vec::new();
    for field in fields {
        for span in &spans {
            let mut one = Document::new();
            one.insert(format!("values.{field}"), span.clone());
            or.push(one);
        }
    }
    doc! { "$or": or }
}

/// Both periods, as ranges on an instant.
fn instant_ranges(w: &Window) -> Vec<Document> {
    [(w.from, w.to), (w.prev_from, w.prev_to)]
        .map(|(from, to)| {
            doc! { "occurredAt": { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) } }
        })
        .to_vec()
}

pub async fn revenue(db: &Database, org: &str, w: &Window) -> Result<Board, mongodb::error::Error> {
    // A refund in the period may belong to a payment made long before it, so payments are read by either day.
    let either = date_ranges(&["paidOn", "refundedOn"], w);
    let payments: Vec<Payment> = values_of(db, org, "revenue", either)
        .await?
        .iter()
        .map(payment_of)
        .collect();
    Ok(business::revenue_board(&payments, w))
}

pub async fn costs(db: &Database, org: &str, w: &Window) -> Result<Board, mongodb::error::Error> {
    let costs: Vec<Cost> = values_of(db, org, "costs", date_ranges(&["date"], w))
        .await?
        .iter()
        .map(cost_of)
        .collect();
    Ok(business::costs_board(&costs, w))
}

pub async fn testing(
    db: &Database,
    org: &str,
    w: &Window,
    suite: Option<&str>,
) -> Result<Board, mongodb::error::Error> {
    // Datetimes are stored as RFC 3339 text, which sorts as time does; a day either side covers any written offset.
    let near = [(w.from, w.to), (w.prev_from, w.prev_to)].map(|(from, to)| {
        doc! { "values.startedAt": { "$gte": crate::period::iso(from - DAY_MS), "$lte": crate::period::iso(to + DAY_MS) } }
    });
    let f = doc! { "$or": near.to_vec() };
    let runs: Vec<Run> = values_of(db, org, "test-runs", f)
        .await?
        .iter()
        .map(run_of)
        .collect();
    Ok(business::testing_board(&runs, w, suite))
}

/// The people who signed up in either period, and what each has done since.
pub async fn members(
    db: &Database,
    org: &str,
    w: &Window,
) -> Result<(Vec<Member>, Vec<Member>), mongodb::error::Error> {
    let c = store::coll(db, EVENTS);
    let signups: Vec<Document> = c
        .aggregate([
            doc! { "$match": { "orgId": org, "eventName": SIGN_UP, "userId": { "$ne": Bson::Null }, "$or": instant_ranges(w) } },
            doc! { "$group": { "_id": "$userId", "at": { "$min": "$occurredAt" } } },
        ])
        .await?
        .try_collect()
        .await?;
    let first: HashMap<String, i64> = signups
        .iter()
        .filter_map(|d| {
            Some((
                d.get_str("_id").ok()?.to_owned(),
                d.get_datetime("at").ok()?.timestamp_millis(),
            ))
        })
        .collect();
    let ids: Vec<&String> = first.keys().collect();
    let mut days: HashMap<String, HashSet<String>> = HashMap::new();
    let mut purchases: HashMap<String, Vec<i64>> = HashMap::new();
    if !ids.is_empty() {
        let mut cursor = c
            .find(doc! { "orgId": org, "userId": { "$in": ids }, "occurredAt": { "$gte": DateTime::from_millis(w.prev_from) } })
            .projection(doc! { "userId": 1, "eventName": 1, "occurredAt": 1 })
            .limit(store::MAX_ROWS)
            .await?;
        while let Some(d) = cursor.try_next().await? {
            let (Ok(user), Ok(at)) = (d.get_str("userId"), d.get_datetime("occurredAt")) else {
                continue;
            };
            let at = at.timestamp_millis();
            days.entry(user.to_owned())
                .or_default()
                .insert(day_key(at, w.offset));
            if d.get_str("eventName") == Ok(PURCHASE) {
                purchases.entry(user.to_owned()).or_default().push(at);
            }
        }
    }
    let (mut now, mut before) = (Vec::new(), Vec::new());
    for (id, signed_up) in first {
        let bought: Vec<i64> = purchases.get(&id).map_or_else(Vec::new, |p| {
            p.iter().copied().filter(|t| *t >= signed_up).collect()
        });
        let mut active: Vec<String> = days
            .get(&id)
            .map_or_else(Vec::new, |d| d.iter().cloned().collect());
        active.sort();
        let m = Member {
            id,
            signed_up,
            active_days: active,
            first_purchase: bought.iter().min().copied(),
            purchases: bought.len() as i64,
        };
        if signed_up >= w.from {
            now.push(m)
        } else {
            before.push(m)
        }
    }
    now.sort_by_key(|a| a.signed_up);
    Ok((now, before))
}

pub async fn growth(
    db: &Database,
    org: &str,
    w: &Window,
    now: i64,
) -> Result<Board, mongodb::error::Error> {
    let (current, previous) = members(db, org, w).await?;
    Ok(business::growth_board(&current, &previous, w, now))
}

/// The product tiles alerts and mails read, from the same figures as the Product page.
pub fn product_tiles(now: &product::Figures, before: &product::Figures) -> Vec<Tile> {
    let f = |v: Option<i64>| v.map(|n| n as f64);
    let mut avg = tile(
        "product-avg-session",
        "Average session",
        0.0,
        0.0,
        "duration",
        "Time in front, per session",
    );
    avg.value = f(now.avg_session_ms);
    avg.previous = f(before.avg_session_ms);
    let mut bounce = tile(
        "product-bounce-rate",
        "Bounce rate",
        0.0,
        0.0,
        "percent",
        "Sessions with one screen or none",
    );
    bounce.value = now.bounce_rate;
    bounce.previous = before.bounce_rate;
    bounce.higher_is_better = false;
    let mut errors = tile(
        "product-errors",
        "Errors",
        now.errors as f64,
        before.errors as f64,
        "number",
        "Crashes, render and network failures",
    );
    errors.higher_is_better = false;
    let mut frustration = tile(
        "product-frustration",
        "Frustrated sessions",
        0.0,
        0.0,
        "percent",
        "Sessions with a rage click, a dead click or repeated going back",
    );
    frustration.value = now.frustration_rate;
    frustration.previous = before.frustration_rate;
    frustration.higher_is_better = false;
    vec![
        tile(
            "product-active-users",
            "Active users",
            now.active_users as f64,
            before.active_users as f64,
            "number",
            "People and signed-out devices seen",
        ),
        tile(
            "product-sessions",
            "Sessions",
            now.sessions as f64,
            before.sessions as f64,
            "number",
            "Visits that began in the period",
        ),
        tile(
            "product-events",
            "Events",
            now.events as f64,
            before.events as f64,
            "number",
            "Everything the apps sent",
        ),
        tile(
            "product-screen-views",
            "Screen views",
            now.screen_views as f64,
            before.screen_views as f64,
            "number",
            "Screens and pages opened",
        ),
        avg,
        bounce,
        errors,
        frustration,
    ]
}

pub async fn product_figures(
    db: &Database,
    org: &str,
    from: i64,
    to: i64,
    narrow: &Narrow,
) -> Result<
    (
        product::Figures,
        Vec<Ev>,
        Vec<product::Sess>,
        HashMap<String, String>,
        bool,
    ),
    mongodb::error::Error,
> {
    let (evs, truncated) =
        store::events_between(db, org, from, to, narrow, Document::new()).await?;
    let (sessions, capped) =
        store::sessions_between(db, org, from, to, narrow, Document::new()).await?;
    let owners = store::owners_for(db, org, &evs).await?;
    Ok((
        product::figures(&evs, &sessions, &owners),
        evs,
        sessions,
        owners,
        truncated || capped,
    ))
}

pub async fn product_board(
    db: &Database,
    org: &str,
    w: &Window,
) -> Result<Board, mongodb::error::Error> {
    let narrow = Narrow::default();
    let (now, ..) = product_figures(db, org, w.from, w.to, &narrow).await?;
    let (before, ..) = product_figures(db, org, w.prev_from, w.prev_to, &narrow).await?;
    let goals = settings::load(db, org).await?.goal_events;
    let (habits, _) = habits::load(db, org, w, &narrow, &goals).await?;
    let mut tiles = product_tiles(&now, &before);
    tiles.extend(habits);
    Ok(Board {
        tiles,
        trends: Vec::new(),
        breakdowns: Vec::new(),
        table: None,
    })
}

/// Whether a yes-or-no field says yes.
pub fn flag(v: &Map<String, Value>, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool) == Some(true)
}

/// One dashboard by name; None for a name there is no dashboard of.
pub async fn load(
    db: &Database,
    org: &str,
    area: &str,
    w: &Window,
    now: i64,
) -> Result<Option<Board>, mongodb::error::Error> {
    Ok(Some(match area {
        "product" => product_board(db, org, w).await?,
        "growth" => growth(db, org, w, now).await?,
        "revenue" => revenue(db, org, w).await?,
        "costs" => costs(db, org, w).await?,
        "testing" => testing(db, org, w, None).await?,
        WORK => worktime::board(db, org, w).await?,
        other => return departments::load(db, org, other, w, now).await,
    }))
}

/// The dashboard a tile is on: the part of its key before the first `-`.
pub fn area_of(tile_key: &str) -> &str {
    tile_key.split('-').next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn reads_records_as_the_dashboards_need_them() {
        let p = payment_of(&map(
            json!({ "reference": "INV-1", "amount": 1200.5, "status": "captured", "paidOn": "2026-12-01" }),
        ));
        assert_eq!(
            (p.amount, p.refunded_amount, p.paid_on.as_str()),
            (1200.5, 0.0, "2026-12-01")
        );
        let c = cost_of(&map(
            json!({ "provider": "OpenAI", "amount": 3, "date": "2026-12-01" }),
        ));
        assert_eq!(c.category, "other");
        let r = run_of(&map(
            json!({ "name": "ci", "suite": "unit", "status": "passed", "startedAt": "2026-12-01T10:00:00Z", "lineCoverage": 81.5 }),
        ));
        assert_eq!(
            (r.started, r.coverage, r.duration_s),
            (1_796_119_200_000, Some(81.5), None)
        );
    }

    #[test]
    fn finds_a_tiles_dashboard() {
        assert_eq!(area_of("revenue-refund-rate"), "revenue");
        assert_eq!(area_of("testing-coverage"), "testing");
        assert_eq!(area_label("costs"), "Costs");
    }

    #[test]
    fn product_tiles_keep_missing_averages_empty() {
        let now = product::Figures {
            active_users: 4,
            sessions: 5,
            avg_session_ms: Some(60_000),
            bounce_rate: Some(20.0),
            ..Default::default()
        };
        let tiles = product_tiles(&now, &product::Figures::default());
        let avg = tiles
            .iter()
            .find(|t| t.key == "product-avg-session")
            .unwrap();
        assert_eq!((avg.value, avg.previous), (Some(60_000.0), None));
        assert!(
            !tiles
                .iter()
                .find(|t| t.key == "product-bounce-rate")
                .unwrap()
                .higher_is_better
        );
    }
}
