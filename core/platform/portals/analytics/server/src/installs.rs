//! App downloads: what the app stores counted, and what the apps told themselves. The two are never added up: a store
//! counts downloads (also the ones nobody opened), an app tells its first start with an `app_install` event. Store
//! numbers are one count per source, day, platform and country, sent with an ingestion key or read from a file; the
//! same day sent again replaces what was there. Every time numbers come in, or are refused, a line of the log says how,
//! when, from which source and what came of it.

use crate::audit;
use crate::boards::SIGN_UP;
use crate::business::{Board, Table, Tile, top_slices};
use crate::departments::{average, down, line, parts, trend, up};
use crate::intake;
use crate::period::{DAY_MS, Window, day_key, day_start, rate};
use crate::routes::manager;
use crate::settings;
use crate::store::{self, EVENTS, SESSIONS, int, ms, s};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars::{self, JsonSchema};
use portal_engine::records::{RecordView, Records};
use portal_engine::sheets::{self, find_column};
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Duration;

/// The dashboard's name.
pub const AREA: &str = "installs";
/// The event an app sends when it starts for the first time.
pub const INSTALL: &str = "app_install";
const DAYS: &str = "_installs_days";
const LOG: &str = "_installs_log";
/// The log keeps a line a year and some days.
const LOG_KEEP: Duration = Duration::from_secs(400 * 24 * 3600);
const LOG_PAGE: i64 = 50;
const PLATFORMS: [(&str, &str); 4] = [
    ("ios", "iPhone and iPad"),
    ("android", "Android"),
    ("desktop", "Computer"),
    ("web", "Web app"),
];
/// The most days sent in one request, and lines read from one file.
const MOST_SENT: usize = 1_000;
const MOST_LINES: usize = 20_000;
/// The most lines that are told to be wrong.
const MOST_PROBLEMS: usize = 20;
const MOST_INSTALLS: i64 = 1_000_000_000;
/// No app store is older.
const FIRST_DAY: &str = "2008-07-10";

pub fn public_router() -> Router<AppState> {
    Router::new().route("/analytics/installs", post(receive))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/analytics/installs/import", post(import))
        .route("/o/{org}/analytics/installs/missing", get(missing))
        .route("/o/{org}/analytics/installs/log", get(log_view))
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, DAYS)
        .create_index(store::index(
            doc! { "orgId": 1, "day": 1, "sourceId": 1, "platform": 1, "country": 1 },
            true,
        ))
        .await?;
    store::coll(db, LOG)
        .create_indexes([
            store::index(doc! { "orgId": 1, "at": -1 }, false),
            store::gone_after("endsAt", Duration::ZERO),
        ])
        .await
        .map(|_| ())
}

/// How numbers came in.
#[derive(Debug, Clone, Copy)]
pub enum Via {
    /// A server of the organization, with an ingestion key.
    Key,
    /// A file somebody brought in.
    File,
    /// An assistant, with the rights of a person.
    Assistant,
}

impl Via {
    fn id(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::File => "file",
            Self::Assistant => "assistant",
        }
    }
}

/// One line of the log: what came in (or why it did not) from `source`, by `by` (an email, or the key's source).
async fn log(
    db: &Database,
    org: &str,
    via: Via,
    source: &str,
    by: &str,
    came: Result<&[Sent], &str>,
) {
    let now = DateTime::now();
    let mut line = doc! {
        "orgId": org, "at": now, "endsAt": DateTime::from_millis(now.timestamp_millis() + LOG_KEEP.as_millis() as i64),
        "via": via.id(), "sourceId": source, "by": by, "ok": came.is_ok(),
    };
    match came {
        Ok(rows) => {
            let days: BTreeSet<&str> = rows.iter().map(|r| r.day.as_str()).collect();
            line.insert("days", days.len() as i64);
            line.insert("first", days.first().copied().unwrap_or_default());
            line.insert("last", days.last().copied().unwrap_or_default());
            line.insert("installs", rows.iter().map(|r| r.installs).sum::<i64>());
        }
        Err(why) => {
            line.insert("problem", why.chars().take(300).collect::<String>());
        }
    }
    if let Err(e) = store::coll(db, LOG).insert_one(line).await {
        tracing::warn!(error = %e, "writing the log of app downloads failed");
    }
}

/// The newest lines of the log, with the names of the sources they were for.
pub async fn log_of(records: &Records, org: &str, page: i64) -> ApiResult<Value> {
    let page = page.max(1);
    let all = doc! { "orgId": org };
    let coll = store::coll(&records.db, LOG);
    let total = coll.count_documents(all.clone()).await?;
    let lines: Vec<Document> = coll
        .find(all)
        .sort(doc! { "at": -1, "_id": -1 })
        .skip(((page - 1) * LOG_PAGE) as u64)
        .limit(LOG_PAGE)
        .await?
        .try_collect()
        .await?;
    let ids: Vec<String> = lines
        .iter()
        .map(|d| s(d, "sourceId"))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let found: Vec<Document> = records
        .coll("sources")
        .find(doc! { "orgId": org, "_id": { "$in": ids } })
        .await?
        .try_collect()
        .await?;
    let names: HashMap<String, String> = found
        .iter()
        .map(RecordView::from_doc)
        .map(|r| (r.id, s_of(&r.values, "name")))
        .collect();
    let items: Vec<Value> = lines
        .iter()
        .map(|d| {
            let at = ms(d, "at");
            let source = s(d, "sourceId");
            json!({
                "at": crate::period::iso(at), "via": s(d, "via"), "by": s(d, "by"), "ok": d.get_bool("ok").unwrap_or(false),
                "source": names.get(&source).cloned().unwrap_or_default(), "sourceId": source,
                "days": d.get("days").map(|_| int(d, "days")), "first": s(d, "first"), "last": s(d, "last"),
                "installs": d.get("installs").map(|_| int(d, "installs")), "problem": s(d, "problem"),
            })
        })
        .collect();
    Ok(json!({ "total": total, "page": page, "pageSize": LOG_PAGE, "items": items }))
}

fn s_of(values: &serde_json::Map<String, Value>, key: &str) -> String {
    values
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct LogQuery {
    page: i64,
}

async fn log_view(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    axum::extract::Query(q): axum::extract::Query<LogQuery>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org, "see how app downloads came in").await?;
    Ok(Json(log_of(&state.records, &org, q.page).await?))
}

/// What one store counted on one day.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Sent {
    /// YYYY-MM-DD, as the store counts days.
    pub day: String,
    /// ios, android, desktop or web.
    pub platform: String,
    /// The country's two letters, like IN; left out when the store did not say.
    pub country: String,
    /// Downloads on that day.
    pub installs: i64,
}

impl Sent {
    /// The row tidied, or what is wrong with it: the field and the words.
    fn checked(mut self, today: &str) -> Result<Self, (&'static str, String)> {
        self.day = self.day.trim().replace('/', "-");
        self.platform = self.platform.trim().to_lowercase();
        self.country = self.country.trim().to_uppercase();
        let real = day_start(&self.day, 0).is_some() && self.day.len() == 10;
        if !real || self.day.as_str() < FIRST_DAY {
            return Err(("day", "Use a day like 2026-12-31.".into()));
        }
        if self.day.as_str() > today {
            return Err(("day", "This day has not come yet.".into()));
        }
        if !PLATFORMS.iter().any(|(k, _)| *k == self.platform) {
            return Err(("platform", "Use ios, android, desktop or web.".into()));
        }
        let letters =
            self.country.len() == 2 && self.country.chars().all(|c| c.is_ascii_uppercase());
        if !self.country.is_empty() && !letters {
            return Err(("country", "Use a country's two letters, like IN.".into()));
        }
        if !(0..=MOST_INSTALLS).contains(&self.installs) {
            return Err(("installs", "Use a whole number from 0 up.".into()));
        }
        Ok(self)
    }
}

/// A day later than the calendar of any organization is a mistake; some are ahead of UTC.
fn tomorrow(now: i64) -> String {
    day_key(now + DAY_MS, 0)
}

async fn put(
    db: &Database,
    org: &str,
    source: &str,
    rows: &[Sent],
) -> Result<(), mongodb::error::Error> {
    let coll = store::coll(db, DAYS);
    for r in rows {
        let key = doc! { "orgId": org, "day": &r.day, "sourceId": source, "platform": &r.platform, "country": &r.country };
        let set = doc! { "$set": { "installs": r.installs, "at": DateTime::now() } };
        let write = || coll.update_one(key.clone(), set.clone()).upsert(true);
        match write().await {
            // The same day sent twice at once: the second try changes it.
            Err(e) if store::is_duplicate(&e) => write().await?,
            other => other?,
        };
    }
    Ok(())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SentBody {
    days: Vec<Sent>,
}

/// `POST /api/analytics/installs`: an organization's own server sends what the stores counted, with an ingestion key.
async fn receive(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<SentBody>,
) -> ApiResult<Response> {
    let from = intake::source_of(&state, &headers).await?;
    let kind = from.values.get("kind").and_then(Value::as_str);
    // The key of a website stands in its pages for anyone to copy: whoever has it could make the numbers up.
    if matches!(kind, Some("website" | "web-app")) {
        return Err(ApiError::forbidden(
            "Send store numbers with the key of an app or a server, not of a website.",
        ));
    }
    let db = &state.records.db;
    let (org, source, who) = (from.org.as_str(), from.source.as_str(), "ingestion key");
    let mut e = FieldErrors::new();
    if b.days.is_empty() || b.days.len() > MOST_SENT {
        e.insert("days".into(), format!("Send 1 to {MOST_SENT} days."));
        log(
            db,
            org,
            Via::Key,
            source,
            who,
            Err(&format!("Send 1 to {MOST_SENT} days.")),
        )
        .await;
        return Err(ApiError::invalid(e));
    }
    let today = tomorrow(store::now());
    let mut rows = Vec::with_capacity(b.days.len());
    for (i, d) in b.days.into_iter().enumerate() {
        match d.checked(&today) {
            Ok(d) => rows.push(d),
            Err((field, words)) => {
                e.insert(format!("days.{i}.{field}"), words);
            }
        }
    }
    if !e.is_empty() {
        let first = e
            .iter()
            .next()
            .map(|(f, w)| format!("{f}: {w}"))
            .unwrap_or_default();
        let told = format!("{} lines are wrong. {first}", e.len());
        log(db, org, Via::Key, source, who, Err(&told)).await;
        return Err(ApiError::invalid(e));
    }
    put(db, org, source, &rows).await?;
    log(db, org, Via::Key, source, who, Ok(&rows)).await;
    let body = json!({ "kept": rows.len() });
    Ok((StatusCode::ACCEPTED, Json(body)).into_response())
}

// ---- A file of past numbers ----

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ImportBody {
    /// The source whose app these are.
    pub source: String,
    /// The platform of the lines that name none.
    pub platform: String,
    /// The file's text: CSV with a heading line.
    pub file: String,
    /// Say what is in it and change nothing.
    pub preview: bool,
}

struct Read {
    rows: Vec<Sent>,
    problems: Vec<Value>,
    wrong: usize,
}

/// Lines of one day, platform and country (a store lists an app's versions apart) are added up.
fn read_file(b: &ImportBody, today: &str) -> Result<Read, String> {
    let sheet = sheets::read(b.file.as_bytes(), "installs.csv")?;
    let column = |names: &[&str]| find_column(&sheet.headers, names);
    let day = column(&["day", "date"]).ok_or("The file needs a column named day or date.")?;
    let installs = column(&[
        "installs",
        "downloads",
        "units",
        "daily device installs",
        "daily user installs",
        "first-time downloads",
        "total downloads",
    ])
    .ok_or("The file needs a column named installs or downloads.")?;
    let platform = column(&["platform", "device platform", "store"]);
    let country = column(&["country", "country code", "storefront", "territory"]);
    if sheet.rows.len() > MOST_LINES {
        return Err(format!(
            "The file has more than {MOST_LINES} lines. Split it by month."
        ));
    }
    let mut sums: BTreeMap<(String, String, String), i64> = BTreeMap::new();
    let (mut problems, mut wrong) = (Vec::new(), 0);
    for (i, row) in sheet.rows.iter().enumerate() {
        let cell = |at: Option<usize>| {
            let text = at.and_then(|at| row.get(at)).map(|t| t.trim().to_owned());
            text.unwrap_or_default()
        };
        let named = cell(platform);
        let sent = Sent {
            day: cell(Some(day)),
            platform: if named.is_empty() {
                b.platform.clone()
            } else {
                named
            },
            country: cell(country),
            installs: cell(Some(installs)).replace(',', "").parse().unwrap_or(-1),
        };
        match sent.checked(today) {
            Ok(r) => {
                *sums.entry((r.day, r.platform, r.country)).or_default() += r.installs;
            }
            Err((_, words)) => {
                wrong += 1;
                if problems.len() < MOST_PROBLEMS {
                    // The heading is line 1.
                    problems.push(json!({ "line": i + 2, "problem": words }));
                }
            }
        }
    }
    let rows = sums
        .into_iter()
        .map(|((day, platform, country), installs)| Sent {
            day,
            platform,
            country,
            installs,
        })
        .collect();
    Ok(Read {
        rows,
        problems,
        wrong,
    })
}

fn bad(field: &str, words: &str) -> ApiError {
    let mut e = FieldErrors::new();
    e.insert(field.into(), words.into());
    ApiError::invalid(e)
}

async fn check_source(records: &Records, org: &str, source: &str) -> ApiResult<()> {
    let known = if source.is_empty() {
        None
    } else {
        records.get(org, "sources", source).await?
    };
    match known.filter(|s| s.deleted_at.is_none()) {
        Some(_) => Ok(()),
        None => Err(bad("source", "Choose a source.")),
    }
}

/// Reads a file of past numbers. Its days replace what was kept of them for that source and platform, so that a
/// corrected file can be read again.
pub async fn import_of(records: &Records, org: &str, by: &str, b: &ImportBody) -> ApiResult<Value> {
    check_source(records, org, &b.source).await?;
    let read = read_file(b, &tomorrow(store::now())).map_err(|e| bad("file", &e))?;
    let days: BTreeSet<&str> = read.rows.iter().map(|r| r.day.as_str()).collect();
    let platforms: BTreeSet<&str> = read.rows.iter().map(|r| r.platform.as_str()).collect();
    let old = doc! {
        "orgId": org, "sourceId": &b.source,
        "day": { "$in": days.iter().copied().collect::<Vec<_>>() },
        "platform": { "$in": platforms.iter().copied().collect::<Vec<_>>() },
    };
    let coll = store::coll(&records.db, DAYS);
    let replaced = coll.distinct("day", old.clone()).await?.len();
    let mut out = json!({
        "days": days.len(), "first": days.first(), "last": days.last(), "platforms": platforms,
        "installs": read.rows.iter().map(|r| r.installs).sum::<i64>(), "replaced": replaced,
        "problems": read.problems, "wrong": read.wrong,
    });
    if b.preview {
        return Ok(out);
    }
    if read.wrong > 0 || read.rows.is_empty() {
        let why = if read.wrong > 0 {
            format!("{} lines of the file are wrong.", read.wrong)
        } else {
            "The file has no lines.".to_owned()
        };
        log(&records.db, org, Via::File, &b.source, by, Err(&why)).await;
        let words = if read.wrong > 0 {
            "Correct the lines that are wrong first."
        } else {
            "The file has no lines."
        };
        return Err(bad("file", words));
    }
    coll.delete_many(old).await?;
    put(&records.db, org, &b.source, &read.rows).await?;
    log(&records.db, org, Via::File, &b.source, by, Ok(&read.rows)).await;
    out["done"] = json!(true);
    let told = json!({ "days": days.len(), "first": days.first(), "last": days.last(), "installs": out["installs"] });
    let about = (b.source.as_str(), "App downloads");
    audit::publish(records, org, by, "app-downloads.imported", about, told).await;
    Ok(out)
}

async fn import(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<ImportBody>,
) -> ApiResult<Json<Value>> {
    let user = manager(&state, &headers, &org, "import app downloads").await?;
    Ok(Json(
        import_of(&state.records, &org, &user.email, &b).await?,
    ))
}

/// The same numbers given one by one, as an assistant does.
pub async fn record_of(
    records: &Records,
    org: &str,
    by: &str,
    source: &str,
    rows: Vec<Sent>,
) -> ApiResult<Value> {
    check_source(records, org, source).await?;
    if rows.is_empty() || rows.len() > MOST_SENT {
        return Err(bad("days", &format!("Send 1 to {MOST_SENT} days.")));
    }
    let today = tomorrow(store::now());
    let rows: Result<Vec<Sent>, (&str, String)> =
        rows.into_iter().map(|r| r.checked(&today)).collect();
    let rows = rows.map_err(|(field, words)| bad(field, &words))?;
    put(&records.db, org, source, &rows).await?;
    log(&records.db, org, Via::Assistant, source, by, Ok(&rows)).await;
    let told =
        json!({ "days": rows.len(), "installs": rows.iter().map(|r| r.installs).sum::<i64>() });
    let about = (source, "App downloads");
    audit::publish(records, org, by, "app-downloads.recorded", about, told).await;
    Ok(json!({ "kept": rows.len() }))
}

// ---- The dashboard ----

/// An app's first start on one device.
#[derive(Debug, Clone, Default)]
struct Start {
    at: i64,
    platform: String,
    version: String,
    country: String,
    /// When somebody signed up on that device, at or after its first start.
    signed_up: Option<i64>,
}

async fn downloads(
    db: &Database,
    org: &str,
    (first, last): &(String, String),
) -> Result<Vec<Sent>, mongodb::error::Error> {
    let rows: Vec<Document> = store::coll(db, DAYS)
        .find(doc! { "orgId": org, "day": { "$gte": first, "$lte": last } })
        .limit(store::MAX_ROWS)
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .map(|d| Sent {
            day: s(d, "day"),
            platform: s(d, "platform"),
            country: s(d, "country"),
            installs: int(d, "installs"),
        })
        .collect())
}

/// Every device whose first start is in one of the two periods.
async fn starts(db: &Database, org: &str, w: &Window) -> Result<Vec<Start>, mongodb::error::Error> {
    let events = store::coll(db, EVENTS);
    let spans = [(w.from, w.to), (w.prev_from, w.prev_to)].map(|(from, to)| {
        doc! { "at": { "$gte": DateTime::from_millis(from), "$lt": DateTime::from_millis(to) } }
    });
    let rows: Vec<Document> = events
        .aggregate([
            doc! { "$match": { "orgId": org, "eventName": INSTALL } },
            doc! { "$sort": { "occurredAt": 1 } },
            doc! { "$group": {
                "_id": "$deviceId", "at": { "$first": "$occurredAt" }, "platform": { "$first": "$platform" },
                "version": { "$first": "$appVersion" }, "session": { "$first": "$sessionId" },
            } },
            doc! { "$match": { "$or": spans.to_vec() } },
            doc! { "$limit": store::MAX_ROWS },
        ])
        .await?
        .try_collect()
        .await?;
    let list = |key: &str| rows.iter().map(|d| s(d, key)).collect::<Vec<String>>();
    let visits: Vec<Document> = store::coll(db, SESSIONS)
        .find(doc! { "orgId": org, "sessionId": { "$in": list("session") } })
        .projection(doc! { "sessionId": 1, "country": 1 })
        .await?
        .try_collect()
        .await?;
    let countries: HashMap<String, String> = visits
        .iter()
        .map(|d| (s(d, "sessionId"), s(d, "country")))
        .collect();
    let signed: Vec<Document> = events
        .find(doc! { "orgId": org, "eventName": SIGN_UP, "deviceId": { "$in": list("_id") } })
        .projection(doc! { "deviceId": 1, "occurredAt": 1 })
        .await?
        .try_collect()
        .await?;
    let mut signups: HashMap<String, Vec<i64>> = HashMap::new();
    for d in &signed {
        let times = signups.entry(s(d, "deviceId")).or_default();
        times.push(ms(d, "occurredAt"));
    }
    Ok(rows
        .iter()
        .map(|d| {
            let at = ms(d, "at");
            let times = signups.get(&s(d, "_id"));
            Start {
                at,
                platform: match s(d, "platform").as_str() {
                    "mweb" => "web".into(),
                    other => other.to_owned(),
                },
                version: s(d, "version"),
                country: countries.get(&s(d, "session")).cloned().unwrap_or_default(),
                signed_up: times.and_then(|t| t.iter().copied().filter(|t| *t >= at).min()),
            }
        })
        .collect())
}

/// What one period says.
struct Figures {
    store: Option<f64>,
    started: f64,
    signed_up: f64,
    /// Sign-ups on the platforms the stores count, of their downloads; None while a day has no store number.
    store_rate: Option<f64>,
    missing: f64,
    days_to_sign_up: Option<f64>,
}

fn signed(list: &[&Start]) -> f64 {
    list.iter().filter(|s| s.signed_up.is_some()).count() as f64
}

fn figures(sent: &[Sent], started: &[&Start], days: i64) -> Figures {
    let counted: HashSet<&str> = sent.iter().map(|r| r.day.as_str()).collect();
    let missing = (days - counted.len() as i64).max(0) as f64;
    let total = sent.iter().map(|r| r.installs).sum::<i64>() as f64;
    let platforms: HashSet<&str> = sent.iter().map(|r| r.platform.as_str()).collect();
    let same = started
        .iter()
        .filter(|s| platforms.contains(s.platform.as_str()) && s.signed_up.is_some())
        .count() as f64;
    let waited = started
        .iter()
        .filter_map(|s| Some((s.signed_up? - s.at) as f64 / DAY_MS as f64));
    Figures {
        store: (!counted.is_empty()).then_some(total),
        started: started.len() as f64,
        signed_up: signed(started),
        store_rate: if missing == 0.0 {
            rate(same.min(total), total)
        } else {
            None
        },
        missing,
        days_to_sign_up: average(waited),
    }
}

fn tiles(both: &[Figures; 2]) -> Vec<Tile> {
    let of = |f: fn(&Figures) -> Option<f64>| both.each_ref().map(f);
    vec![
        up(
            "installs-store",
            "Downloads in the stores",
            "number",
            of(|f| f.store),
            "What the app stores counted, as far as you sent it",
        ),
        up(
            "installs-started",
            "First starts",
            "number",
            of(|f| Some(f.started)),
            "Devices whose app sent app_install for the first time",
        ),
        up(
            "installs-sign-ups",
            "Signed up after that",
            "number",
            of(|f| Some(f.signed_up)),
            "Of those devices, the ones somebody signed up on since",
        ),
        up(
            "installs-start-rate",
            "First start to sign-up",
            "percent",
            of(|f| rate(f.signed_up, f.started)),
            "Of the devices that started the app in the period",
        ),
        up(
            "installs-store-rate",
            "Download to sign-up",
            "percent",
            of(|f| f.store_rate),
            "Of the downloads in the stores; only when every day has a store number",
        ),
        down(
            "installs-days-to-sign-up",
            "Days to sign-up",
            "days",
            of(|f| f.days_to_sign_up),
            "From the first start, on average",
        ),
        down(
            "installs-missing-days",
            "Days without a store number",
            "number",
            of(|f| Some(f.missing)),
            "Send or import them to compare the two",
        ),
    ]
}

/// The most countries in the table.
const MOST_ROWS: usize = 100;

fn countries(sent: &[Sent], started: &[&Start]) -> Option<Table> {
    let mut by: BTreeMap<&str, (Option<i64>, Vec<&Start>)> = BTreeMap::new();
    for r in sent {
        let one = by.entry(&r.country).or_default();
        one.0 = Some(one.0.unwrap_or(0) + r.installs);
    }
    for s in started {
        by.entry(&s.country).or_default().1.push(s);
    }
    let mut rows: Vec<(String, Vec<Option<f64>>)> = by
        .into_iter()
        .map(|(country, (store, list))| {
            let name = if country.is_empty() {
                "Not known"
            } else {
                country
            };
            let n = list.len() as f64;
            let up = signed(&list);
            let row = vec![store.map(|n| n as f64), Some(n), Some(up), rate(up, n)];
            (name.to_owned(), row)
        })
        .collect();
    let size = |r: &(String, Vec<Option<f64>>)| r.1[0].unwrap_or(0.0) + r.1[1].unwrap_or(0.0);
    rows.sort_by(|a, b| size(b).total_cmp(&size(a)));
    rows.truncate(MOST_ROWS);
    (!rows.is_empty()).then(|| Table {
        title: "By country".into(),
        columns: vec![
            ("Downloads in the stores".into(), "number"),
            ("First starts".into(), "number"),
            ("Signed up".into(), "number"),
            ("First start to sign-up".into(), "percent"),
        ],
        rows,
    })
}

fn board_from(sent: [&[Sent]; 2], started: &[Start], w: &Window) -> Board {
    let inside = [(w.from, w.to), (w.prev_from, w.prev_to)].map(|(from, to)| {
        started
            .iter()
            .filter(|s| (from..to).contains(&s.at))
            .collect::<Vec<&Start>>()
    });
    // The days of the period as its chart counts them: a period that ends now has begun its last day.
    let days =
        [(w.from, w.to), (w.prev_from, w.prev_to)].map(|(from, to)| whole_days(from, to, w.offset));
    let both = [
        figures(sent[0], &inside[0], days[0]),
        figures(sent[1], &inside[1], days[1]),
    ];
    let at = |r: &Sent| Some((day_start(&r.day, w.offset)?, r.installs as f64));
    let here = &inside[0];
    let mut stores: HashMap<String, f64> = HashMap::new();
    for r in sent[0] {
        *stores.entry(r.platform.clone()).or_default() += r.installs as f64;
    }
    let mut versions: HashMap<String, f64> = HashMap::new();
    for s in here.iter().filter(|s| !s.version.is_empty()) {
        *versions.entry(s.version.clone()).or_default() += 1.0;
    }
    let label = |key: &str| {
        let known = PLATFORMS.iter().find(|(k, _)| *k == key);
        known.map_or(key, |(_, l)| l).to_owned()
    };
    let lines = vec![
        line(
            "store",
            "Downloads in the stores",
            sent[0].iter().filter_map(at),
            w,
        ),
        line(
            "started",
            "First starts",
            here.iter().map(|s| (s.at, 1.0)),
            w,
        ),
        line(
            "signed",
            "Signed up",
            here.iter().filter_map(|s| Some((s.signed_up?, 1.0))),
            w,
        ),
    ];
    let title = "Downloads, first starts and sign-ups";
    Board {
        tiles: tiles(&both),
        trends: vec![trend("installs-day", title, "number", lines, w)],
        breakdowns: vec![
            parts(
                "installs-platforms",
                "Downloads by platform",
                "number",
                top_slices(stores, 4, label),
            ),
            parts(
                "installs-versions",
                "First starts by app version",
                "number",
                top_slices(versions, 8, str::to_owned),
            ),
        ],
        table: countries(sent[0], here),
    }
}

/// Calendar days in `[from, to)`.
fn whole_days(from: i64, to: i64, offset: i64) -> i64 {
    let number = |at: i64| (at + offset * 60_000).div_euclid(DAY_MS);
    number(to - 1) - number(from) + 1
}

pub async fn board(db: &Database, org: &str, w: &Window) -> Result<Board, mongodb::error::Error> {
    let span = |from: i64, to: i64| crate::business::day_span(from, to, w.offset);
    let now = downloads(db, org, &span(w.from, w.to)).await?;
    let before = downloads(db, org, &span(w.prev_from, w.prev_to)).await?;
    let started = starts(db, org, w).await?;
    Ok(board_from([&now, &before], &started, w))
}

/// The last days without a store number, for who sends them: the newest first, at most 31.
pub async fn missing_of(db: &Database, org: &str, now: i64) -> ApiResult<Vec<String>> {
    let offset = settings::offset_for(db, org).await?;
    let (first, last) = (
        day_key(now - 31 * DAY_MS, offset),
        day_key(now - DAY_MS, offset),
    );
    let have: HashSet<String> = downloads(db, org, &(first, last))
        .await?
        .into_iter()
        .map(|r| r.day)
        .collect();
    Ok((1..=31)
        .map(|n| day_key(now - n * DAY_MS, offset))
        .filter(|d| !have.contains(d))
        .collect())
}

async fn missing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org, "see which days are missing").await?;
    let days = missing_of(&state.records.db, &org, store::now()).await?;
    Ok(Json(json!({ "days": days })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::departments::tests::{fortnight, noon, value};

    fn sent(day: &str, platform: &str, country: &str, installs: i64) -> Sent {
        Sent {
            day: day.into(),
            platform: platform.into(),
            country: country.into(),
            installs,
        }
    }

    #[test]
    fn checks_a_day_of_a_store() {
        let ok = sent(" 2026/12/01", "iOS", "in", 4).checked("2026-12-02");
        assert_eq!(ok, Ok(sent("2026-12-01", "ios", "IN", 4)));
        let wrong = |s: Sent| s.checked("2026-12-02").unwrap_err().0;
        assert_eq!(wrong(sent("12/01/2026", "ios", "", 1)), "day");
        assert_eq!(wrong(sent("2026-12-03", "ios", "", 1)), "day");
        assert_eq!(wrong(sent("1999-12-03", "ios", "", 1)), "day");
        assert_eq!(wrong(sent("2026-12-01", "symbian", "", 1)), "platform");
        assert_eq!(wrong(sent("2026-12-01", "ios", "India", 1)), "country");
        assert_eq!(wrong(sent("2026-12-01", "ios", "", -1)), "installs");
    }

    #[test]
    fn reads_a_stores_own_file() {
        let body = |file: &str| ImportBody {
            platform: "android".into(),
            file: file.into(),
            ..ImportBody::default()
        };
        let file = "Date,Country,App Version,Daily Device Installs\n2026-12-01,IN,1,\"1,200\"\n2026-12-01,IN,2,5\nyesterday,IN,2,5\n2026-12-01,IN,2,many\n";
        let read = read_file(&body(file), "2026-12-02").unwrap();
        assert_eq!(read.rows, [sent("2026-12-01", "android", "IN", 1205)]);
        assert_eq!(
            (read.wrong, read.problems[0]["line"].as_u64()),
            (2, Some(4))
        );
        let err = |file: &str| read_file(&body(file), "2026-12-02").err().unwrap();
        assert!(err("Country,Installs\nIN,1\n").contains("day or date"));
        assert!(err("Date,Country\n2026-12-01,IN\n").contains("installs or downloads"));
    }

    #[test]
    fn never_adds_the_stores_to_the_apps() {
        let w = fortnight();
        let start = |day: i64, country: &str, signed: Option<i64>| Start {
            at: noon(day),
            platform: "ios".into(),
            version: "2.0".into(),
            country: country.into(),
            signed_up: signed.map(noon),
        };
        let started = [
            start(2, "IN", Some(4)),
            start(3, "IN", None),
            start(3, "", None),
            start(-5, "IN", None),
        ];
        let some = [sent("2026-12-01", "ios", "IN", 10)];
        let b = board_from([&some, &[]], &started, &w);
        let of = |k: &str| value(&b.tiles, k);
        assert_eq!(of("installs-store"), Some(10.0));
        assert_eq!(of("installs-started"), Some(3.0));
        assert_eq!(b.tiles[1].previous, Some(1.0));
        assert_eq!(b.tiles[0].previous, None, "nobody sent it: not zero");
        assert_eq!(of("installs-start-rate"), Some(33.3));
        assert_eq!(of("installs-store-rate"), None, "thirteen days are missing");
        assert_eq!(of("installs-missing-days"), Some(13.0));
        assert_eq!(of("installs-days-to-sign-up"), Some(2.0));
        let t = b.table.unwrap();
        let row = [10.0, 2.0, 1.0, 50.0].map(Some).to_vec();
        assert_eq!(t.rows[0], ("IN".into(), row));
        assert_eq!(t.rows[1].1[0], None);
        let all: Vec<Sent> = (1..=14)
            .map(|d| sent(&format!("2026-12-{d:02}"), "ios", "", 5))
            .collect();
        let b = board_from([&all, &[]], &started, &w);
        assert_eq!(value(&b.tiles, "installs-store-rate"), Some(1.4));
        assert_eq!(b.breakdowns[0].slices[0].label, "iPhone and iPad");
    }
}
