//! Numbers that live at providers: Google Analytics reports of a GA4 property, ratings and reviews of the apps in the
//! App Store and Google Play, and the code quality SonarQube measured. This portal holds no key: it asks Integrations
//! (`analytics.connection-requests.created`, answered by `integrations.connection-answers.created`), which reads them
//! with the organization's connection. Answers are kept for a few minutes, so a page opened twice asks once.

use crate::business::{Board, Line as Series, Slice, Table, Tile, Trend};
use crate::departments::{down, parts, up};
use crate::period::{PeriodQuery, Window, day_key, rate, series_from_days};
use crate::routes::{manager, scope, window_json};
use crate::store::{self, coll};
use crate::store_days;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::bson::{DateTime, doc};
use portal_engine::asks::Line;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::Records;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

pub const LINE: Line = Line {
    portal: "analytics",
    table: "_asks",
    fallback: "The provider could not be read. Check its connection in Integrations.",
};
const SETTINGS: &str = "_outside";
const CACHE: &str = "_outside_cache";
/// How long an answer is kept.
const KEPT_MS: i64 = 10 * 60_000;
/// Reviews a page lists.
const REVIEWS: usize = 50;

/// Which property, apps and project are read, and through which connection of Integrations (empty: its default).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Outside {
    pub ga_property: String,
    pub ga_connection: String,
    pub apple_app_id: String,
    pub apple_connection: String,
    pub play_package: String,
    pub play_connection: String,
    pub sonar_project: String,
    pub sonar_branch: String,
    pub sonar_connection: String,
}

fn digits(s: &str, len: std::ops::RangeInclusive<usize>) -> bool {
    len.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

/// An Android package name: two or more parts, each starting with a letter.
pub fn package_ok(p: &str) -> bool {
    let parts: Vec<&str> = p.split('.').collect();
    p.len() <= 150
        && parts.len() >= 2
        && parts.iter().all(|x| {
            x.starts_with(|c: char| c.is_ascii_alphabetic())
                && x.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

fn key_ok(s: &str, most: usize, extra: &[char]) -> bool {
    s.len() <= most
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c) || extra.contains(&c))
}

impl Outside {
    fn trimmed(mut self) -> Self {
        for f in [
            &mut self.ga_property,
            &mut self.ga_connection,
            &mut self.apple_app_id,
            &mut self.apple_connection,
            &mut self.play_package,
            &mut self.play_connection,
            &mut self.sonar_project,
            &mut self.sonar_branch,
            &mut self.sonar_connection,
        ] {
            *f = f.trim().to_owned();
        }
        self
    }

    pub fn check(&self) -> Result<(), FieldErrors> {
        let mut e = FieldErrors::new();
        let mut bad = |ok: bool, field: &str, words: &str| {
            if !ok {
                e.insert(field.into(), words.into());
            }
        };
        let empty_or = |s: &str, ok: bool| s.is_empty() || ok;
        bad(
            empty_or(&self.ga_property, digits(&self.ga_property, 4..=20)),
            "gaProperty",
            "The property id is a number, like 312345678 (Admin, Property details).",
        );
        bad(
            empty_or(&self.apple_app_id, digits(&self.apple_app_id, 6..=12)),
            "appleAppId",
            "The Apple ID of the app is a number, like 1234567890 (App Store Connect, App information).",
        );
        bad(
            empty_or(&self.play_package, package_ok(&self.play_package)),
            "playPackage",
            "Write the package name like com.example.app.",
        );
        bad(
            key_ok(&self.sonar_project, 400, &['.', ':']),
            "sonarProject",
            "Write the project key as SonarQube shows it, without spaces.",
        );
        bad(
            key_ok(&self.sonar_branch, 255, &['.', '/']),
            "sonarBranch",
            "Write the branch name without spaces.",
        );
        for (field, v) in [
            ("gaConnection", &self.ga_connection),
            ("appleConnection", &self.apple_connection),
            ("playConnection", &self.play_connection),
            ("sonarConnection", &self.sonar_connection),
        ] {
            bad(
                key_ok(v, 64, &[]),
                field,
                "Paste the connection's id from Integrations, or leave it empty for the default one.",
            );
        }
        if e.is_empty() { Ok(()) } else { Err(e) }
    }
}

pub async fn load(db: &mongodb::Database, org: &str) -> ApiResult<Outside> {
    let found = coll(db, SETTINGS).find_one(doc! { "_id": org }).await?;
    Ok(found
        .and_then(|d| d.get_str("v").ok().map(str::to_owned))
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/analytics/outside",
            get(read_settings).put(save_settings),
        )
        .route("/o/{org}/analytics/outside/google", get(google))
        .route("/o/{org}/analytics/outside/stores", get(stores))
        .route("/o/{org}/analytics/outside/code", get(code))
        .merge(store_days::router())
}

pub async fn ensure_indexes(db: &mongodb::Database) -> mongodb::error::Result<()> {
    LINE.ensure_indexes(db).await?;
    store_days::ensure_indexes(db).await?;
    coll(db, CACHE)
        .create_index(store::gone_after("endsAt", Duration::ZERO))
        .await
        .map(|_| ())
}

async fn read_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Outside>> {
    state.org(&headers, &org).await?;
    Ok(Json(load(&state.records.db, &org).await?))
}

pub async fn save(records: &Records, org: &str, by: &str, set: Outside) -> ApiResult<Outside> {
    let set = set.trimmed();
    set.check().map_err(ApiError::invalid)?;
    let v = serde_json::to_string(&set).unwrap_or_default();
    coll(&records.db, SETTINGS)
        .update_one(
            doc! { "_id": org },
            doc! { "$set": { "v": v, "by": by, "at": DateTime::now() } },
        )
        .upsert(true)
        .await?;
    coll(&records.db, CACHE)
        .delete_many(doc! { "orgId": org })
        .await?;
    crate::audit::publish(
        records,
        org,
        by,
        "outside-settings.updated",
        (org, "Providers read by Analytics"),
        json!(set),
    )
    .await;
    Ok(set)
}

async fn save_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(set): Json<Outside>,
) -> ApiResult<Json<Outside>> {
    let user = manager(
        &state,
        &headers,
        &org,
        "choose what Analytics reads from providers",
    )
    .await?;
    Ok(Json(save(&state.records, &org, &user.email, set).await?))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Fresh {
    /// Read again now instead of the answer of the last minutes.
    fresh: bool,
}

/// What Integrations answered to `kind` with `args`, kept a few minutes.
pub async fn asked(
    records: &Records,
    org: &str,
    by: &str,
    (kind, connection, args): (&str, &str, Value),
    fresh: bool,
) -> ApiResult<Value> {
    let key = format!("{org}|{kind}|{connection}|{args}");
    let rows = coll(&records.db, CACHE);
    if !fresh
        && let Some(d) = rows.find_one(doc! { "_id": &key }).await?
        && let Ok(v) = serde_json::from_str(d.get_str("answer").unwrap_or_default())
    {
        return Ok(v);
    }
    let answer = LINE.ask(records, org, kind, connection, args, by).await?;
    let ends = DateTime::from_millis(store::now() + KEPT_MS);
    rows.update_one(
        doc! { "_id": &key },
        doc! { "$set": { "orgId": org, "answer": answer.to_string(), "endsAt": ends } },
    )
    .upsert(true)
    .await?;
    Ok(answer)
}

fn missing(what: &str) -> ApiError {
    ApiError::bad_request(format!(
        "Nothing to read yet: write the {what} under Choose what is read."
    ))
}

fn num(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn rows(v: &Value, key: &str) -> Vec<Value> {
    v.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn tile(
    key: &str,
    label: &str,
    format: &'static str,
    now: Option<f64>,
    before: Option<f64>,
    more_is_better: bool,
) -> Tile {
    if more_is_better {
        up(key, label, format, [now, before], "")
    } else {
        down(key, label, format, [now, before], "")
    }
}

fn slices(list: &[Value], name: &str, value: &str) -> Vec<Slice> {
    list.iter()
        .take(10)
        .map(|r| Slice {
            key: text(r, name),
            label: if text(r, name).is_empty() {
                "(not set)".into()
            } else {
                text(r, name)
            },
            value: num(r, value).unwrap_or(0.0),
        })
        .collect()
}

// ---- Google Analytics ----

/// The dates of the period and of the compared one, as GA4 reads them.
fn ga_args(property: &str, w: &Window) -> Value {
    let day = |ms: i64| day_key(ms, w.offset);
    json!({ "property": property, "from": day(w.from), "to": day(w.to - 1), "previousFrom": day(w.prev_from), "previousTo": day(w.prev_to - 1) })
}

/// A GA4 report as a dashboard: totals of both periods, the days, where people came from, and the pages they read.
pub fn ga_board(a: &Value, w: &Window) -> Board {
    let (now, before) = (&a["totals"], &a["previous"]);
    let pair = |k: &str| (num(now, k), num(before, k));
    let seconds = |k: &str| {
        let (n, b) = pair(k);
        (n.map(|x| x * 1000.0), b.map(|x| x * 1000.0))
    };
    let percent = |k: &str| {
        let (n, b) = pair(k);
        (
            n.map(|x| crate::period::round1(x * 100.0)),
            b.map(|x| crate::period::round1(x * 100.0)),
        )
    };
    let t = |key: &str, label: &str, format: &'static str, (n, b): (Option<f64>, Option<f64>)| {
        tile(key, label, format, n, b, true)
    };
    let tiles = vec![
        t("ga-users", "Active users", "number", pair("activeUsers")),
        t("ga-new", "New users", "number", pair("newUsers")),
        t("ga-sessions", "Sessions", "number", pair("sessions")),
        t("ga-views", "Page views", "number", pair("views")),
        t(
            "ga-engaged",
            "Engagement rate",
            "percent",
            percent("engagementRate"),
        ),
        t(
            "ga-time",
            "Average session",
            "duration",
            seconds("averageSessionDuration"),
        ),
    ];
    let days = rows(a, "days");
    let series = |key: &str, label: &str| Series {
        key: key.into(),
        label: label.into(),
        values: series_from_days(
            days.iter()
                .filter_map(|d| Some((d["day"].as_str()?, num(d, key)?))),
            w,
        ),
    };
    let trend = Trend {
        key: "ga-days".into(),
        title: "Users, sessions and views".into(),
        format: "number",
        buckets: w.buckets.clone(),
        series: vec![
            series("activeUsers", "Active users"),
            series("sessions", "Sessions"),
            series("views", "Views"),
        ],
    };
    let pages = rows(a, "pages");
    let table = (!pages.is_empty()).then(|| Table {
        title: "Pages".into(),
        columns: vec![("Views".into(), "number"), ("Users".into(), "number")],
        rows: pages
            .iter()
            .take(50)
            .map(|p| (text(p, "path"), vec![num(p, "views"), num(p, "users")]))
            .collect(),
    });
    Board {
        tiles,
        trends: vec![trend],
        breakdowns: vec![
            parts(
                "ga-sources",
                "Sessions by source",
                "number",
                slices(&rows(a, "sources"), "source", "sessions"),
            ),
            parts(
                "ga-countries",
                "Users by country",
                "number",
                slices(&rows(a, "countries"), "country", "users"),
            ),
            parts(
                "ga-devices",
                "Users by device",
                "number",
                slices(&rows(a, "devices"), "device", "users"),
            ),
        ],
        table,
    }
}

async fn google(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(f): Query<Fresh>,
) -> ApiResult<Json<Value>> {
    let (user, _) = state.org(&headers, &org).await?;
    Ok(Json(
        google_of(&state.records, &org, &user.email, &q, f.fresh).await?,
    ))
}

pub async fn google_of(
    records: &Records,
    org: &str,
    by: &str,
    q: &PeriodQuery,
    fresh: bool,
) -> ApiResult<Value> {
    let set = load(&records.db, org).await?;
    if set.ga_property.is_empty() {
        return Err(missing("Google Analytics property id"));
    }
    let (w, _) = scope(&records.db, org, q).await?;
    let ask = (
        "analytics.ga-report",
        set.ga_connection.as_str(),
        ga_args(&set.ga_property, &w),
    );
    let a = asked(records, org, by, ask, fresh).await?;
    Ok(json!({ "window": window_json(&w), "board": ga_board(&a, &w), "property": set.ga_property }))
}

// ---- App stores ----

/// One review as both stores tell it.
pub fn review(store: &str, r: &Value) -> Value {
    json!({ "store": store, "rating": num(r, "rating"), "title": text(r, "title"), "text": text(r, "text"),
        "author": text(r, "author"), "at": text(r, "at"), "version": text(r, "version"), "territory": text(r, "territory"),
        "replied": !text(r, "reply").is_empty() })
}

fn instant(r: &Value) -> Option<i64> {
    crate::period::parse_instant(r["at"].as_str()?)
}

fn average(list: &[&Value]) -> Option<f64> {
    let stars: Vec<f64> = list.iter().filter_map(|r| num(r, "rating")).collect();
    (!stars.is_empty())
        .then(|| crate::period::round1(stars.iter().sum::<f64>() / stars.len() as f64))
}

/// Reviews of both stores as a dashboard: the average and count of the period, low ratings, stars, and per store.
pub fn store_board(reviews: &[Value], w: &Window) -> Board {
    let within = |from: i64, to: i64, store: Option<&str>| -> Vec<&Value> {
        reviews
            .iter()
            .filter(|r| instant(r).is_some_and(|t| (from..to).contains(&t)))
            .filter(|r| store.is_none_or(|s| r["store"] == s))
            .collect()
    };
    let both = |store: Option<&str>| {
        (
            within(w.from, w.to, store),
            within(w.prev_from, w.prev_to, store),
        )
    };
    let (all, before) = both(None);
    let low = |l: &[&Value]| {
        l.iter()
            .filter(|r| num(r, "rating").is_some_and(|s| s <= 2.0))
            .count() as f64
    };
    let count = |l: &[&Value]| Some(l.len() as f64);
    let (apple, apple_before) = both(Some("apple"));
    let (play, play_before) = both(Some("play"));
    let tiles = vec![
        tile(
            "store-rating",
            "Average rating",
            "number",
            average(&all),
            average(&before),
            true,
        ),
        tile(
            "store-reviews",
            "Reviews",
            "number",
            count(&all),
            count(&before),
            true,
        ),
        tile(
            "store-low",
            "Low ratings (1 or 2)",
            "number",
            Some(low(&all)),
            Some(low(&before)),
            false,
        ),
        tile(
            "store-apple",
            "App Store rating",
            "number",
            average(&apple),
            average(&apple_before),
            true,
        ),
        tile(
            "store-play",
            "Google Play rating",
            "number",
            average(&play),
            average(&play_before),
            true,
        ),
        tile(
            "store-replied",
            "Answered",
            "percent",
            rate(
                all.iter().filter(|r| r["replied"] == true).count() as f64,
                all.len() as f64,
            ),
            None,
            true,
        ),
    ];
    let stars = (1..=5)
        .rev()
        .map(|n| Slice {
            key: n.to_string(),
            label: format!("{n} stars"),
            value: all
                .iter()
                .filter(|r| num(r, "rating") == Some(f64::from(n)))
                .count() as f64,
        })
        .collect();
    Board {
        tiles,
        trends: vec![],
        breakdowns: vec![parts("store-stars", "Ratings", "number", stars)],
        table: None,
    }
}

async fn stores(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<PeriodQuery>,
    Query(f): Query<Fresh>,
) -> ApiResult<Json<Value>> {
    let (user, _) = state.org(&headers, &org).await?;
    Ok(Json(
        stores_of(&state.records, &org, &user.email, &q, f.fresh).await?,
    ))
}

pub async fn stores_of(
    records: &Records,
    org: &str,
    by: &str,
    q: &PeriodQuery,
    fresh: bool,
) -> ApiResult<Value> {
    let set = load(&records.db, org).await?;
    let apps = store_days::apps(&set);
    if apps.is_empty() {
        return Err(missing("App Store app id or the Google Play package"));
    }
    let (w, _) = scope(&records.db, org, q).await?;
    let (mut reviews, mut stars) = (Vec::new(), Vec::new());
    let mut problems = Vec::new();
    for app in &apps {
        match store_days::read(records, org, by, app, w.prev_from, fresh).await {
            Ok((read, _)) => reviews.extend(read),
            Err(e) => problems.push(json!({ "store": app.name, "error": e.message })),
        }
        // What was read is kept too, so the figures also know what the store no longer tells.
        stars.extend(store_days::kept(&records.db, org, app, w.prev_from).await?);
    }
    reviews.sort_by_key(|r| std::cmp::Reverse(instant(r)));
    let board = store_board(&stars, &w);
    reviews.truncate(REVIEWS);
    Ok(
        json!({ "window": window_json(&w), "board": board, "reviews": reviews, "problems": problems }),
    )
}

// ---- SonarQube ----

/// What SonarQube measured as a dashboard: findings, coverage, duplication and debt of the project now.
pub fn code_board(a: &Value) -> Board {
    let m = &a["measures"];
    let n = |k: &str| num(m, k);
    let tiles = vec![
        tile("code-bugs", "Bugs", "number", n("bugs"), None, false),
        tile(
            "code-vulnerabilities",
            "Vulnerabilities",
            "number",
            n("vulnerabilities"),
            None,
            false,
        ),
        tile(
            "code-hotspots",
            "Security hotspots",
            "number",
            n("security_hotspots"),
            None,
            false,
        ),
        tile(
            "code-smells",
            "Code smells",
            "number",
            n("code_smells"),
            None,
            false,
        ),
        tile(
            "code-coverage",
            "Coverage",
            "percent",
            n("coverage"),
            None,
            true,
        ),
        tile(
            "code-duplication",
            "Duplicated lines",
            "percent",
            n("duplicated_lines_density"),
            None,
            false,
        ),
        tile(
            "code-debt",
            "Technical debt",
            "duration",
            n("sqale_index").map(|min| min * 60_000.0),
            None,
            false,
        ),
        tile(
            "code-lines",
            "Lines of code",
            "number",
            n("ncloc"),
            None,
            true,
        ),
    ];
    let issues = rows(a, "issues");
    let by_severity = ["BLOCKER", "CRITICAL", "MAJOR", "MINOR", "INFO"]
        .iter()
        .map(|s| Slice {
            key: s.to_lowercase(),
            label: format!("{}{}", &s[..1], s[1..].to_lowercase()),
            value: issues.iter().filter(|i| text(i, "severity") == *s).count() as f64,
        })
        .filter(|s| s.value > 0.0)
        .collect();
    Board {
        tiles,
        trends: vec![],
        breakdowns: vec![parts(
            "code-severity",
            "Open issues by severity",
            "number",
            by_severity,
        )],
        table: None,
    }
}

async fn code(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(f): Query<Fresh>,
) -> ApiResult<Json<Value>> {
    let (user, _) = state.org(&headers, &org).await?;
    Ok(Json(
        code_of(&state.records, &org, &user.email, f.fresh).await?,
    ))
}

pub async fn code_of(records: &Records, org: &str, by: &str, fresh: bool) -> ApiResult<Value> {
    let set = load(&records.db, org).await?;
    if set.sonar_project.is_empty() {
        return Err(missing("SonarQube project key"));
    }
    let args = json!({ "project": set.sonar_project, "branch": set.sonar_branch });
    let a = asked(
        records,
        org,
        by,
        ("sonarqube.quality", set.sonar_connection.as_str(), args),
        fresh,
    )
    .await?;
    let issues: Vec<Value> = rows(&a, "issues")
        .iter()
        .take(100)
        .map(|i| json!({ "type": text(i, "type"), "severity": text(i, "severity"), "message": text(i, "message"),
            "file": text(i, "component"), "line": num(i, "line"), "rule": text(i, "rule") }))
        .collect();
    Ok(
        json!({ "project": set.sonar_project, "gate": text(&a, "gate"), "conditions": rows(&a, "conditions"),
        "board": code_board(&a), "issues": issues, "analysedAt": text(&a, "analysedAt") }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fortnight, noon, value};
    use crate::period::iso;

    #[test]
    fn checks_what_is_written() {
        let ok = Outside {
            ga_property: "312345678".into(),
            apple_app_id: "1234567890".into(),
            play_package: "com.example.app".into(),
            sonar_project: "acme:web".into(),
            sonar_branch: "release/1.2".into(),
            ga_connection: "c-1".into(),
            ..Outside::default()
        };
        assert_eq!(ok.check(), Ok(()));
        assert_eq!(Outside::default().check(), Ok(()));
        let bad = Outside {
            ga_property: "G-12".into(),
            apple_app_id: "12".into(),
            play_package: "example".into(),
            sonar_project: "a b".into(),
            sonar_branch: "a b".into(),
            play_connection: "x y".into(),
            ..Outside::default()
        }
        .check()
        .unwrap_err();
        let fields: Vec<&str> = bad.keys().map(String::as_str).collect();
        assert_eq!(
            fields,
            [
                "appleAppId",
                "gaProperty",
                "playConnection",
                "playPackage",
                "sonarBranch",
                "sonarProject"
            ]
        );
        assert!(!package_ok("com.1x") && !package_ok("com..x") && package_ok("in.shop_1.app"));
        let padded = Outside {
            ga_property: " 1234 ".into(),
            ..Outside::default()
        }
        .trimmed();
        assert_eq!(padded.ga_property, "1234");
    }

    #[test]
    fn a_google_report_becomes_a_dashboard() {
        let w = fortnight();
        let a = json!({
            "totals": { "activeUsers": 120, "newUsers": 80, "sessions": 300, "views": 900, "engagementRate": 0.613, "averageSessionDuration": 75.5 },
            "previous": { "activeUsers": 100 },
            "days": [{ "day": w.buckets[0], "activeUsers": 10, "sessions": 20, "views": 40 }],
            "pages": [{ "path": "/", "views": 500, "users": 90 }],
            "sources": [{ "source": "google / organic", "sessions": 200 }, { "source": "", "sessions": 3 }],
            "countries": [{ "country": "India", "users": 100 }],
            "devices": [{ "device": "mobile", "users": 70 }],
        });
        let b = ga_board(&a, &w);
        assert_eq!(value(&b.tiles, "ga-users"), Some(120.0));
        assert_eq!(b.tiles[0].previous, Some(100.0));
        assert_eq!(value(&b.tiles, "ga-engaged"), Some(61.3));
        assert_eq!(value(&b.tiles, "ga-time"), Some(75_500.0));
        assert_eq!(b.tiles[1].previous, None);
        assert_eq!(b.trends[0].series[0].values[0], 10.0);
        assert_eq!(b.breakdowns[0].slices[1].label, "(not set)");
        assert_eq!(b.table.unwrap().rows[0].0, "/");
        assert!(ga_board(&json!({}), &w).table.is_none());
        let args = ga_args("123", &w);
        assert_eq!(args["to"], json!(w.buckets.last().unwrap()));
    }

    #[test]
    fn a_long_period_adds_the_days_of_a_week_up() {
        let w = crate::period::last_days(60, 0, noon(14));
        assert!(w.buckets.len() < 15, "weeks: {:?}", w.buckets);
        let day = |n: i64| json!({ "day": day_key(noon(n), 0), "sessions": 5 });
        let b = ga_board(&json!({ "days": [day(1), day(2), day(3)] }), &w);
        assert_eq!(b.trends[0].series[1].values.iter().sum::<f64>(), 15.0);
        assert_eq!(
            b.trends[0].series[1]
                .values
                .iter()
                .copied()
                .fold(0.0, f64::max),
            15.0
        );
    }

    #[test]
    fn reviews_of_both_stores_become_a_dashboard() {
        let w = fortnight();
        let at = |day: i64| iso(noon(day));
        let reviews = [
            review(
                "apple",
                &json!({ "rating": 5, "at": at(3), "reply": "Thanks" }),
            ),
            review(
                "play",
                &json!({ "rating": 1, "at": at(4), "text": "Crashes" }),
            ),
            review("play", &json!({ "rating": 4, "at": at(-10) })),
            review("play", &json!({ "at": "not a time" })),
        ];
        let b = store_board(&reviews, &w);
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(
            (of("store-rating"), of("store-reviews"), of("store-low")),
            (Some(3.0), Some(2.0), Some(1.0))
        );
        assert_eq!(
            (of("store-apple"), of("store-play"), of("store-replied")),
            (Some(5.0), Some(1.0), Some(50.0))
        );
        assert_eq!(b.tiles[0].previous, Some(4.0));
        let stars: Vec<f64> = b.breakdowns[0].slices.iter().map(|s| s.value).collect();
        assert_eq!(stars, [1.0, 0.0, 0.0, 0.0, 1.0]);
        assert_eq!(average(&[]), None);
    }

    #[test]
    fn what_sonarqube_measured_becomes_a_dashboard() {
        let a = json!({ "measures": { "bugs": 2, "coverage": 81.4, "sqale_index": 90 },
            "issues": [{ "severity": "MAJOR" }, { "severity": "MAJOR" }, { "severity": "BLOCKER" }] });
        let b = code_board(&a);
        assert_eq!(value(&b.tiles, "code-bugs"), Some(2.0));
        assert_eq!(value(&b.tiles, "code-debt"), Some(5_400_000.0));
        assert_eq!(value(&b.tiles, "code-smells"), None);
        let s: Vec<(&str, f64)> = b.breakdowns[0]
            .slices
            .iter()
            .map(|s| (s.label.as_str(), s.value))
            .collect();
        assert_eq!(s, [("Blocker", 1.0), ("Major", 2.0)]);
    }
}
