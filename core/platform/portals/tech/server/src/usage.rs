//! How much processor and memory each service of the platform used, for a month back. The server tools tell what the
//! containers use at this moment; here a row holds an hour of those looks, with the usual and the highest of each service.

use crate::clock::{DAY_MS, HOUR_MS, format, now_ms};
use crate::routes::platform;
use crate::server::{Days, window};
use crate::servertools::{CLOCK, ServerTools};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

const ROWS: &str = "tech_container_usage";
const KEPT_SECONDS: u64 = 31 * 86_400;

fn rows(db: &Database) -> Collection<Document> {
    db.collection(ROWS)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let gone = IndexOptions::builder()
        .expire_after(Duration::from_secs(KEPT_SECONDS))
        .build();
    let by_time = IndexModel::builder()
        .keys(doc! { "at": 1 })
        .options(gone)
        .build();
    rows(db).create_index(by_time).await?;
    Ok(())
}

/// Adds what the containers use now to this hour.
pub async fn keep(records: &Records, tools: &ServerTools) -> Result<(), String> {
    if !tools.there() {
        return Ok(());
    }
    let found = tools
        .get("/containers?usage=true", CLOCK)
        .await
        .map_err(|e| e.message)?;
    let (mut more, mut most) = (Document::new(), Document::new());
    for c in found["containers"].as_array().into_iter().flatten() {
        // A name with a dot would open a level of its own in the row.
        let service = c["service"].as_str().unwrap_or_default().replace('.', "_");
        let used = |key: &str| c["usage"][key].as_f64();
        let (Some(cpu), Some(memory)) = (used("cpu"), used("memory")) else {
            continue;
        };
        if service.is_empty() || service.starts_with('$') {
            continue;
        }
        let part = format!("services.{service}");
        more.insert(format!("{part}.looks"), 1.0);
        for (key, now) in [("cpu", cpu), ("memory", memory)] {
            more.insert(format!("{part}.{key}"), now);
            most.insert(format!("{part}.{key}Peak"), now);
        }
    }
    if more.is_empty() {
        return Ok(());
    }
    let hour = now_ms().div_euclid(HOUR_MS) * HOUR_MS;
    let change =
        doc! { "$inc": more, "$max": most, "$setOnInsert": { "at": DateTime::from_millis(hour) } };
    rows(&records.db)
        .update_one(doc! { "_id": hour }, change)
        .upsert(true)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// What one service used in some time.
#[derive(Debug, Clone, Copy, Default)]
struct Used {
    looks: f64,
    cpu: f64,
    memory: f64,
    cpu_peak: f64,
    memory_peak: f64,
}

impl Used {
    fn of(d: &Document) -> Self {
        let n = |k: &str| d.get_f64(k).unwrap_or(0.0);
        Self {
            looks: n("looks"),
            cpu: n("cpu"),
            memory: n("memory"),
            cpu_peak: n("cpuPeak"),
            memory_peak: n("memoryPeak"),
        }
    }

    fn add(&mut self, other: &Self) {
        self.looks += other.looks;
        self.cpu += other.cpu;
        self.memory += other.memory;
        self.cpu_peak = self.cpu_peak.max(other.cpu_peak);
        self.memory_peak = self.memory_peak.max(other.memory_peak);
    }

    fn usual(&self, sum: f64) -> f64 {
        round(sum / self.looks.max(1.0))
    }

    fn shown(&self) -> Value {
        json!({ "cpu": self.usual(self.cpu), "cpuPeak": round(self.cpu_peak), "memory": self.usual(self.memory), "memoryPeak": round(self.memory_peak) })
    }
}

fn round(n: f64) -> f64 {
    (n * 10.0).round() / 10.0
}

async fn history(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Days>,
) -> ApiResult<Json<Value>> {
    platform(&s, &h, &org).await?;
    let (days, span) = window(q.days);
    // A row holds an hour, so a day has a point for every hour.
    let span = span.max(HOUR_MS);
    let since = DateTime::from_millis(now_ms() - days * DAY_MS);
    let mut found = rows(&s.records.db)
        .find(doc! { "at": { "$gte": since } })
        .await?;
    let mut services: BTreeMap<String, Used> = BTreeMap::new();
    let mut points: BTreeMap<i64, BTreeMap<String, Used>> = BTreeMap::new();
    while let Some(row) = found.try_next().await? {
        let at = row.get_datetime("at").map_or(0, |d| d.timestamp_millis());
        let point = points.entry(at.div_euclid(span) * span).or_default();
        for (name, used) in row.get_document("services").into_iter().flatten() {
            let used = used.as_document().map(Used::of).unwrap_or_default();
            services.entry(name.clone()).or_default().add(&used);
            point.entry(name.clone()).or_default().add(&used);
        }
    }
    let mut services: Vec<(String, Used)> = services.into_iter().collect();
    services.sort_by(|(_, a), (_, b)| b.usual(b.cpu).total_cmp(&a.usual(a.cpu)));
    // The chart shows one service: the one that was asked for, or else the busiest.
    let chosen = q
        .service
        .filter(|n| services.iter().any(|(name, _)| name == n))
        .or_else(|| services.first().map(|(n, _)| n.clone()));
    let line = |(at, mut all): (i64, BTreeMap<String, Used>)| {
        let mut point = all.remove(chosen.as_deref()?)?.shown();
        point["at"] = json!(format(at));
        Some(point)
    };
    let named = |(name, used): &(String, Used)| {
        let mut row = used.shown();
        row["name"] = json!(name);
        row
    };
    Ok(Json(json!({
        "days": days, "chosen": chosen,
        "services": services.iter().map(named).collect::<Vec<_>>(),
        "points": points.into_iter().filter_map(line).collect::<Vec<_>>(),
    })))
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/tech/container-usage", get(history))
}
