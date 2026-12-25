//! The machine the platform runs on and its database. Linux tells processor, memory and load in `/proc` (a container
//! sees the machine's own); the disk is the one the database writes to, as the database measures it. A reading is
//! kept every five minutes for a month, and plain rules turn it into advice. Nothing here belongs to an organization.

use crate::clock::{DAY_MS, HOUR_MS, format, now_ms};
use crate::routes::platform;
use crate::{pace, readings};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Extension, Json, Router};
use futures::{StreamExt, TryStreamExt};
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Client, Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const SAMPLES: &str = "tech_server_samples";
pub const EVERY: Duration = Duration::from_secs(300);
const EVERY_MS: i64 = 300_000;
const KEPT_SECONDS: u64 = 31 * 86_400;
/// Between the two looks at the processor's counters.
const LOOK: Duration = Duration::from_millis(400);
/// Databases and collections measured for one page.
const SHOWN: usize = 100;
const AT_ONCE: usize = 8;

/// Reads a file of `/proc` by its name; the tests answer with text of their own.
#[derive(Clone)]
pub struct Machine(pub fn(&str) -> Option<String>);

impl Default for Machine {
    fn default() -> Self {
        Self(|name| std::fs::read_to_string(format!("/proc/{name}")).ok())
    }
}

/// Processor time so far: in use, and in all.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cpu {
    busy: f64,
    total: f64,
}

fn words(line: &str) -> Vec<f64> {
    line.split_whitespace()
        .filter_map(|w| w.parse().ok())
        .collect()
}

/// `/proc/stat`: the counters of all processors together, and how many there are.
fn cpu(stat: &str) -> Option<(Cpu, usize)> {
    let all = words(stat.lines().find_map(|l| l.strip_prefix("cpu "))?);
    let total: f64 = all.iter().take(8).sum();
    // Idle, and waiting for the disk.
    let idle = all.get(3)? + all.get(4).unwrap_or(&0.0);
    let one = |l: &&str| {
        l.strip_prefix("cpu")
            .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
    };
    let cores = stat.lines().filter(one).count().max(1);
    Some((
        Cpu {
            busy: total - idle,
            total,
        },
        cores,
    ))
}

/// Used and total bytes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Room {
    used: f64,
    total: f64,
}

impl Room {
    fn percent(self) -> f64 {
        share(self.used, self.total)
    }

    fn shown(self) -> Value {
        json!({ "used": self.used, "total": self.total, "percent": self.percent() })
    }
}

/// `part` of `whole` in percent, with one digit after the point.
fn share(part: f64, whole: f64) -> f64 {
    if whole > 0.0 {
        (part / whole * 1000.0).round() / 10.0
    } else {
        0.0
    }
}

/// `/proc/meminfo`: memory, and the part of the disk that stands in for it.
fn memory(text: &str) -> Option<(Room, Room)> {
    let of = |name: &str| {
        let line = text
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))?;
        Some(words(line).first()? * 1024.0)
    };
    let room = |total: f64, free: f64| Room {
        used: (total - free).max(0.0),
        total,
    };
    let swap = room(
        of("SwapTotal").unwrap_or(0.0),
        of("SwapFree").unwrap_or(0.0),
    );
    Some((room(of("MemTotal")?, of("MemAvailable")?), swap))
}

/// A number however the database wrote it.
fn number(d: &Document, key: &str) -> Option<f64> {
    match d.get(key)? {
        Bson::Double(n) => Some(*n),
        Bson::Int32(n) => Some(f64::from(*n)),
        Bson::Int64(n) => n.to_string().parse().ok(),
        _ => None,
    }
}

async fn disk(db: &Database) -> Option<Room> {
    let stats = db.run_command(doc! { "dbStats": 1 }).await.ok()?;
    let total = number(&stats, "fsTotalSize").filter(|t| *t > 0.0)?;
    Some(Room {
        used: number(&stats, "fsUsedSize")?,
        total,
    })
}

/// One look at the machine.
struct Now {
    cores: usize,
    cpu: f64,
    load: Vec<f64>,
    memory: Room,
    swap: Room,
    disk: Option<Room>,
    up_seconds: Option<f64>,
    system: Option<String>,
}

async fn look(db: &Database, machine: &Machine) -> Option<Now> {
    let read = machine.0;
    let (first, cores) = cpu(&read("stat")?)?;
    tokio::time::sleep(LOOK).await;
    let (second, _) = cpu(&read("stat")?)?;
    let (memory, swap) = memory(&read("meminfo")?)?;
    Some(Now {
        cores,
        cpu: share(second.busy - first.busy, second.total - first.total).clamp(0.0, 100.0),
        load: words(&read("loadavg").unwrap_or_default())
            .into_iter()
            .take(3)
            .collect(),
        memory,
        swap,
        disk: disk(db).await,
        up_seconds: words(&read("uptime").unwrap_or_default()).first().copied(),
        system: read("sys/kernel/osrelease").map(|v| v.trim().to_owned()),
    })
}

/// How full the machine is now, in percent.
#[derive(Debug, Clone, Copy)]
pub struct Full {
    pub cpu: f64,
    pub memory: f64,
    pub disk: Option<f64>,
}

pub async fn full(db: &Database, machine: &Machine) -> Option<Full> {
    let now = look(db, machine).await?;
    Some(Full {
        cpu: now.cpu,
        memory: now.memory.percent(),
        disk: now.disk.map(Room::percent),
    })
}

/// What Tests hears while a stress test runs.
const LOAD: &str = "tech.server-load.created";

/// A stress test that reported (`tests.stress-runs.updated`) hears how full the machine is at that moment, so that it is
/// watched and can stop. Only the answer to a running one is a look at the machine: Tests keeps it without a change of
/// the run, so nothing goes round in circles.
pub async fn stress_reported(
    records: &Records,
    machine: &Machine,
    ev: &Envelope,
) -> Result<(), String> {
    let run = &ev.data["values"];
    let reported = ev.data["changed"]
        .as_array()
        .is_some_and(|c| c.iter().any(|k| k == "lastReportAt"));
    let ours = ev.kind == "tests.stress-runs.updated" && ev.source == "tests";
    if !ours || !reported || run["status"] != "running" || !records.events {
        return Ok(());
    }
    let Some(now) = full(&records.db, machine).await else {
        return Ok(());
    };
    let values =
        json!({ "run": ev.data["id"], "cpu": now.cpu, "memory": now.memory, "disk": now.disk });
    let data = json!({ "id": ev.id, "title": "", "values": values, "changed": [], "source": null });
    let ev = Envelope::new(
        LOAD,
        "tech",
        &ev.org_id,
        readings::PLATFORM,
        ev.hops + 1,
        data,
    );
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox
        .insert_one(ev.outbox_doc())
        .await
        .map_err(|e| e.to_string())?;
    records.outbox_ready.notify_one();
    Ok(())
}

fn samples(db: &Database) -> Collection<Document> {
    db.collection(SAMPLES)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let gone = IndexOptions::builder()
        .expire_after(Duration::from_secs(KEPT_SECONDS))
        .build();
    let by_time = IndexModel::builder()
        .keys(doc! { "at": 1 })
        .options(gone)
        .build();
    samples(db).create_index(by_time).await?;
    Ok(())
}

/// A kept reading, as Analytics hears it.
fn told(row: &Document) -> Value {
    let at = row.get_datetime("at").map_or(0, |d| d.timestamp_millis());
    let of = |key: &str| number(row, key);
    let v = json!({ "cpu": of("cpu"), "memory": of("memory"), "disk": of("disk"), "load": of("load"), "up": of("up") });
    readings::reading(at, v, Vec::new())
}

/// Every reading of the last month, the oldest first.
pub async fn kept(db: &Database) -> mongodb::error::Result<Vec<Value>> {
    let rows = samples(db).find(doc! {}).sort(doc! { "at": 1 }).await?;
    let rows: Vec<Document> = rows.try_collect().await?;
    Ok(rows.iter().map(told).collect())
}

/// Keeps one reading and gives it back; off a Linux machine there is none.
pub async fn keep(records: &Records, machine: &Machine) -> Result<Option<Value>, String> {
    let Some(now) = look(&records.db, machine).await else {
        return Ok(None);
    };
    let slot = now_ms().div_euclid(EVERY_MS) * EVERY_MS;
    let load = now.load.first().copied().unwrap_or(0.0);
    let row = doc! {
        "_id": slot, "at": DateTime::from_millis(slot), "cpu": now.cpu, "memory": now.memory.percent(),
        "disk": now.disk.map(Room::percent), "load": load, "up": now.up_seconds,
    };
    let said = told(&row);
    samples(&records.db)
        .replace_one(doc! { "_id": slot }, row)
        .upsert(true)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Some(said))
}

/// The middle and the highest of some readings.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Level {
    usual: f64,
    peak: f64,
}

fn level(values: impl Iterator<Item = f64>) -> Level {
    let (mut n, mut sum, mut peak) = (0.0, 0.0, 0.0_f64);
    for v in values {
        n += 1.0;
        sum += v;
        peak = peak.max(v);
    }
    let round = |x: f64| (x * 10.0).round() / 10.0;
    Level {
        usual: if n > 0.0 { round(sum / n) } else { 0.0 },
        peak: round(peak),
    }
}

fn say(tone: &str, text: String) -> Value {
    json!({ "tone": tone, "text": text })
}

/// What the readings (oldest first) say about the machine's size, worst first.
fn advice(rows: &[Document], now: &Now) -> Vec<Value> {
    let of = |key: &'static str| rows.iter().filter_map(move |r| number(r, key));
    let mut all = Vec::new();
    if let Some(d) = now.disk {
        let full = d.percent();
        if full >= 90.0 {
            all.push(say("error", format!("The disk is {full}% full. Make room or add disk today: a full disk stops the database.")));
        } else if full >= 80.0 {
            all.push(say(
                "warning",
                format!("The disk is {full}% full. Plan more disk, or remove old backups."),
            ));
        } else if let Some(days) = days_left(rows, full).filter(|d| *d <= 60) {
            all.push(say(
                "warning",
                format!("At the pace of these days the disk is full in about {days} days."),
            ));
        }
    }
    let memory = level(of("memory"));
    if memory.usual >= 85.0 {
        all.push(say(
            "warning",
            format!(
                "Memory is usually {}% in use. A machine with more memory would be safer.",
                memory.usual
            ),
        ));
    }
    let busy = of("cpu").filter(|v| *v >= 80.0).count();
    if !rows.is_empty() && busy * 10 >= rows.len() {
        all.push(say("warning", "The processor is at 80% or more in at least one of ten readings. More processors, or fewer jobs at once, would help.".into()));
    }
    if rows.len() < 288 {
        all.push(say(
            "info",
            "There is less than a day of readings: this advice gets better with time.".into(),
        ));
    } else if all.is_empty() {
        all.push(say(
            "success",
            "The machine has room to spare: nothing needs changing.".into(),
        ));
    }
    all
}

/// Days until the disk is full, from how much fuller it got between the first and the last day of readings.
fn days_left(rows: &[Document], full: f64) -> Option<i64> {
    let at = |r: &Document| r.get_datetime("at").map_or(0, |d| d.timestamp_millis());
    let (first, last) = (rows.first()?, rows.last()?);
    let days = (at(last) - at(first)).div_euclid(DAY_MS);
    if days < 3 {
        return None;
    }
    let edge = |from: i64| {
        let within = |r: &&Document| (from..from + DAY_MS).contains(&at(r));
        level(rows.iter().filter(within).filter_map(|r| number(r, "disk"))).usual
    };
    let grown = edge(at(last) - DAY_MS + 1) - edge(at(first));
    let count: f64 = days.to_string().parse().ok()?;
    (grown > 0.5).then(|| {
        let left = (100.0 - full) / (grown / count);
        format!("{left:.0}").parse().unwrap_or(i64::MAX)
    })
}

/// The readings as at most some 200 points: each the usual value of its span.
fn points(rows: &[Document], span: i64) -> Vec<Value> {
    let mut spans: BTreeMap<i64, Vec<&Document>> = BTreeMap::new();
    for r in rows {
        let at = r.get_datetime("at").map_or(0, |d| d.timestamp_millis());
        spans.entry(at.div_euclid(span) * span).or_default().push(r);
    }
    spans
        .into_iter()
        .map(|(at, rs)| {
            let of = |key: &str| level(rs.iter().filter_map(|r| number(r, key))).usual;
            json!({ "at": format(at), "cpu": of("cpu"), "memory": of("memory"), "disk": of("disk"), "load": of("load") })
        })
        .collect()
}

#[derive(Deserialize)]
pub struct Days {
    pub days: Option<i64>,
    /// The service a chart of the containers shows.
    pub service: Option<String>,
}

/// The window a page asks for, and how long a point of it lasts.
pub fn window(days: Option<i64>) -> (i64, i64) {
    match days {
        Some(1) => (1, 2 * EVERY_MS),
        Some(30) => (30, 4 * HOUR_MS),
        _ => (7, HOUR_MS),
    }
}

async fn traffic(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Days>,
) -> ApiResult<Json<Value>> {
    platform(&s, &h, &org).await?;
    let (days, span) = window(q.days);
    Ok(Json(pace::history(&s.records.db, days, span).await?))
}

async fn server(
    State(s): State<AppState>,
    Extension(machine): Extension<Machine>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Days>,
) -> ApiResult<Json<Value>> {
    platform(&s, &h, &org).await?;
    let db = &s.records.db;
    let (days, span) = window(q.days);
    let Some(now) = look(db, &machine).await else {
        return Ok(Json(json!({ "readable": false })));
    };
    let since = DateTime::from_millis(now_ms() - days * DAY_MS);
    let rows: Vec<Document> = samples(db)
        .find(doc! { "at": { "$gte": since } })
        .sort(doc! { "at": 1 })
        .await?
        .try_collect()
        .await?;
    let of = |key: &str| {
        let l = level(rows.iter().filter_map(|r| number(r, key)));
        json!({ "usual": l.usual, "peak": l.peak })
    };
    Ok(Json(json!({
        "readable": true, "days": days,
        "now": { "cores": now.cores, "cpu": now.cpu, "load": now.load, "memory": now.memory.shown(), "swap": now.swap.shown(),
            "disk": now.disk.map(Room::shown), "upSeconds": now.up_seconds, "system": now.system },
        "levels": { "cpu": of("cpu"), "memory": of("memory"), "disk": of("disk"), "load": of("load") },
        "points": points(&rows, span), "advice": advice(&rows, &now),
    })))
}

// ---- The database ----

/// The databases this portal's sign-in may see: at least its own.
async fn names(client: &Client, own: &str) -> Vec<String> {
    let seen = client
        .list_database_names()
        .authorized_databases(true)
        .await
        .unwrap_or_default();
    let mut all: Vec<String> = seen
        .into_iter()
        .filter(|n| !["admin", "config", "local"].contains(&n.as_str()) && n != own)
        .collect();
    all.sort();
    all.insert(0, own.to_owned());
    all.truncate(SHOWN);
    all
}

/// Sizes and counts of a database or a collection, by the names the page uses; null when the sign-in may not ask.
type Keys = [(&'static str, &'static str); 5];

async fn measured(db: Database, command: Document, name: String, keys: &Keys) -> Value {
    let stats = db.run_command(command).await.unwrap_or_default();
    let mut row = json!({ "name": name });
    for (from, to) in keys {
        row[*to] = json!(number(&stats, from));
    }
    row
}

/// What a database holds, by the names the page uses.
const SIZES: Keys = [
    ("collections", "parts"),
    ("objects", "records"),
    ("dataSize", "data"),
    ("storageSize", "stored"),
    ("indexSize", "indexes"),
];

/// The databases this portal's sign-in may see, each with its size.
async fn sized(client: &Client, all: Vec<String>) -> Vec<Value> {
    futures::stream::iter(all)
        .map(|n| async move {
            let one = client.database(&n);
            measured(one, doc! { "dbStats": 1 }, n, &SIZES).await
        })
        .buffered(AT_ONCE)
        .collect()
        .await
}

/// The databases added up, how fast they answer and how full the disk is; then each of them.
pub async fn sizes(db: &Database) -> (Value, Vec<Value>) {
    let client = db.client();
    let rows = sized(client, names(client, db.name()).await).await;
    let sum = |key: &str| rows.iter().filter_map(|r| r[key].as_f64()).sum::<f64>();
    let well = health(db).await;
    let v = json!({
        "data": sum("data"), "stored": sum("stored"), "indexes": sum("indexes"), "records": sum("records"),
        "collections": sum("parts"), "databases": rows.len(), "ms": well["ms"], "answers": i64::from(well["answers"] == true),
        "connections": well["connections"]["current"], "disk": disk(db).await.map(Room::percent),
    });
    let parts = rows
        .into_iter()
        .map(|r| json!({ "name": r["name"], "v": { "data": r["data"], "stored": r["stored"], "indexes": r["indexes"], "records": r["records"] } }))
        .collect();
    (v, parts)
}

async fn health(db: &Database) -> Value {
    let started = Instant::now();
    let answers = db.run_command(doc! { "ping": 1 }).await.is_ok();
    let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let admin = db.client().database("admin");
    let build = db
        .run_command(doc! { "buildInfo": 1 })
        .await
        .unwrap_or_default();
    // Needs a right the portal may not have; the page then says so.
    let status = admin
        .run_command(doc! { "serverStatus": 1 })
        .await
        .unwrap_or_default();
    let connections = status
        .get_document("connections")
        .ok()
        .map(|c| json!({ "current": number(c, "current"), "available": number(c, "available") }));
    json!({ "answers": answers, "ms": ms, "version": build.get_str("version").ok(),
        "upSeconds": number(&status, "uptime"), "connections": connections })
}

#[derive(Deserialize)]
struct Which {
    name: Option<String>,
}

async fn database(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Which>,
) -> ApiResult<Json<Value>> {
    platform(&s, &h, &org).await?;
    let db = &s.records.db;
    let client = db.client();
    let all = names(client, db.name()).await;
    let chosen = q.name.unwrap_or_else(|| db.name().to_owned());
    if !all.contains(&chosen) {
        return Err(ApiError::not_found("No such database."));
    }
    let databases = sized(client, all).await;
    const PARTS: Keys = [
        ("count", "records"),
        ("size", "data"),
        ("storageSize", "stored"),
        ("totalIndexSize", "indexes"),
        ("nindexes", "parts"),
    ];
    let inside = client.database(&chosen);
    let mut collections = inside.list_collection_names().await.unwrap_or_default();
    collections.sort();
    let total = collections.len();
    collections.truncate(SHOWN);
    let collections: Vec<Value> = futures::stream::iter(collections)
        .map(|n| measured(inside.clone(), doc! { "collStats": &n }, n, &PARTS))
        .buffered(AT_ONCE)
        .collect()
        .await;
    let fs = disk(db).await.map(Room::shown);
    Ok(Json(
        json!({ "health": health(db).await, "disk": fs, "own": db.name(), "databases": databases,
        "chosen": chosen, "collections": collections, "collectionCount": total }),
    ))
}

pub fn router(machine: Machine) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/tech/server", get(server))
        .route("/o/{org}/tech/database", get(database))
        .route("/o/{org}/tech/server/traffic", get(traffic))
        .layer(Extension(machine))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::Tech;
    use crate::tests::world_of;
    use axum::http::{Method, StatusCode};
    use std::sync::atomic::{AtomicU32, Ordering};

    static LOOKS: AtomicU32 = AtomicU32::new(0);

    pub fn pretend(name: &str) -> Option<String> {
        let text = match name {
            "stat" => {
                let n = LOOKS.fetch_add(1, Ordering::SeqCst);
                let (busy, idle) = (100 + n * 30, 1000 + n * 70);
                format!("cpu  {busy} 0 0 {idle} 0 0 0 0 0 0\ncpu0 1 0 0 1\ncpu1 1 0 0 1\nintr 5\n")
            }
            "meminfo" => "MemTotal: 1000 kB\nMemFree: 1 kB\nMemAvailable: 250 kB\nSwapTotal: 100 kB\nSwapFree: 90 kB\n".into(),
            "loadavg" => "0.50 0.40 0.30 1/200 99\n".into(),
            "uptime" => "90061.5 1000.0\n".into(),
            _ => return None,
        };
        Some(text)
    }

    fn row(day: i64, memory: f64, cpu: f64, disk: f64) -> Document {
        doc! { "at": DateTime::from_millis(day * DAY_MS), "memory": memory, "cpu": cpu, "disk": disk, "load": 1 }
    }

    fn at_disk(percent: f64) -> Now {
        Now {
            cores: 2,
            cpu: 1.0,
            load: vec![],
            memory: Room {
                used: 1.0,
                total: 2.0,
            },
            swap: Room {
                used: 0.0,
                total: 0.0,
            },
            disk: Some(Room {
                used: percent,
                total: 100.0,
            }),
            up_seconds: None,
            system: None,
        }
    }

    #[test]
    fn proc_files_are_read() {
        let (c, cores) = cpu("cpu  10 0 10 70 10 0 0 0 5 5\ncpu0 1\ncpu1 1\n").unwrap();
        assert_eq!(
            c,
            Cpu {
                busy: 20.0,
                total: 100.0
            }
        );
        assert_eq!(cores, 2);
        assert!(cpu("intr 1").is_none() && cpu("cpu  1 2\n").is_none());
        let (m, swap) = memory("MemTotal: 4 kB\nMemAvailable: 1 kB\n").unwrap();
        assert_eq!((m.percent(), swap.percent()), (75.0, 0.0));
        assert!(memory("MemFree: 4 kB").is_none());
        assert_eq!(number(&doc! { "a": 3_i64, "b": "x" }, "a"), Some(3.0));
        assert_eq!(number(&doc! { "b": "x" }, "b"), None);
    }

    #[test]
    fn advice_follows_the_readings() {
        let tones = |rows: &[Document], disk: f64| -> Vec<String> {
            let all = advice(rows, &at_disk(disk));
            all.iter()
                .map(|a| a["tone"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(tones(&[], 95.0), ["error", "info"]);
        assert_eq!(tones(&[], 85.0), ["warning", "info"]);
        let calm: Vec<Document> = (0..300).map(|_| row(1, 40.0, 5.0, 40.0)).collect();
        assert_eq!(tones(&calm, 40.0), ["success"]);
        let tight: Vec<Document> = (0..300).map(|_| row(1, 90.0, 85.0, 40.0)).collect();
        assert_eq!(tones(&tight, 40.0), ["warning", "warning"]);
        // 40% to 60% in ten days: 30% left is fifteen days.
        let grows = [row(0, 1.0, 1.0, 40.0), row(10, 1.0, 1.0, 60.0)];
        assert_eq!(days_left(&grows, 70.0), Some(15));
        assert_eq!(tones(&grows, 70.0), ["warning", "info"]);
        assert_eq!(days_left(&grows[..1], 70.0), None);
        assert_eq!(
            days_left(&[row(0, 1.0, 1.0, 60.0), row(9, 1.0, 1.0, 60.0)], 60.0),
            None
        );
    }

    #[test]
    fn readings_become_points() {
        let rows = [
            row(0, 10.0, 0.0, 1.0),
            row(0, 20.0, 0.0, 1.0),
            row(1, 5.0, 0.0, 1.0),
        ];
        let p = points(&rows, DAY_MS);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0]["memory"], 15.0);
    }

    #[tokio::test]
    async fn the_platform_team_sees_the_machine_and_its_database() {
        let w = world_of(Tech {
            machine: Machine(pretend),
            ..Tech::default()
        })
        .await;
        for _ in 0..2 {
            keep(&w.h.records, &Machine(pretend)).await.unwrap();
        }
        let (s, r) = w.call(&w.root, Method::GET, "/server?days=1", None).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(r["now"]["cores"], 2);
        assert_eq!(r["now"]["cpu"], 30.0);
        assert_eq!(r["now"]["memory"]["percent"], 75.0);
        assert_eq!(r["now"]["load"][0], 0.5);
        assert!(!r["points"].as_array().unwrap().is_empty());
        assert_eq!(r["levels"]["memory"]["peak"], 75.0);
        for days in ["30", "7"] {
            let (_, r) = w
                .call(&w.root, Method::GET, &format!("/server?days={days}"), None)
                .await;
            assert_eq!(r["days"].to_string(), days);
        }

        let (s, r) = w.call(&w.root, Method::GET, "/database", None).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(r["health"]["answers"], true);
        assert!(r["health"]["version"].is_string());
        assert_eq!(r["chosen"], r["own"]);
        let list = r["collections"].as_array().unwrap();
        assert!(list.iter().any(|c| c["parts"].as_f64() > Some(0.0)));
        let (s, _) = w
            .call(&w.root, Method::GET, "/database?name=not-there", None)
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND);
        for path in ["/server", "/database"] {
            let (s, _) = w.call(&w.owner, Method::GET, path, None).await;
            assert_eq!(s, StatusCode::FORBIDDEN);
        }
        w.h.drop().await;
    }

    #[tokio::test]
    async fn off_a_linux_machine_nothing_is_kept() {
        let nothing = Machine(|_| None);
        let w = world_of(Tech {
            machine: nothing.clone(),
            ..Tech::default()
        })
        .await;
        keep(&w.h.records, &nothing).await.unwrap();
        let (_, r) = w.call(&w.root, Method::GET, "/server", None).await;
        assert_eq!(r, json!({ "readable": false }));
        assert_eq!(
            samples(&w.h.records.db)
                .count_documents(doc! {})
                .await
                .unwrap(),
            0
        );
        w.h.drop().await;
    }

    #[tokio::test]
    async fn a_running_stress_test_hears_how_full_the_machine_is() {
        let tech = Tech {
            machine: Machine(pretend),
            ..Tech::default()
        };
        let w = crate::tests::world_with(tech, true).await;
        let says = |status: &str, changed: &str, from: &str| {
            let data = json!({ "id": "s1", "title": "", "values": { "status": status }, "changed": [changed], "source": null });
            Envelope::new(
                "tests.stress-runs.updated",
                from,
                crate::tests::ORG,
                "runner@tests",
                0,
                data,
            )
        };
        for quiet in [
            says("completed", "lastReportAt", "tests"),
            says("running", "message", "tests"),
            says("running", "lastReportAt", "crm"),
        ] {
            w.h.send(quiet).await;
        }
        assert!(w.h.told(LOAD).await.is_empty());
        w.h.send(says("running", "lastReportAt", "tests")).await;
        let told = w.h.told(LOAD).await;
        assert_eq!(told.len(), 1);
        assert_eq!(
            (&told[0]["run"], &told[0]["memory"]),
            (&json!("s1"), &json!(75.0))
        );
        let nothing = Machine(|_| None);
        let ev = says("running", "lastReportAt", "tests");
        stress_reported(&w.h.records, &nothing, &ev).await.unwrap();
        assert_eq!(w.h.told(LOAD).await.len(), 1);
        w.h.drop().await;
    }
}
