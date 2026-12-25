//! How many requests the portals answered, how many failed and how long they took, beside the readings of the machine.
//! Every portal tells its sums every five minutes (`<portal>.pace.snapshot`, `portal_engine::pace`); here one row holds
//! five minutes of all portals together, for as long as the machine's own readings. What never reached a portal (the
//! web server in front, the super-admin) is not in it.

use crate::clock::{DAY_MS, format, now_ms};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::pace::{PLATFORM, STEPS, Sums, TOLD};
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

const ROWS: &str = "tech_pace";
const SLOT_MS: i64 = 300_000;
const KEPT_SECONDS: u64 = 31 * 86_400;

fn rows(db: &Database) -> Collection<Document> {
    db.collection(ROWS)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    keep_a_month(&rows(db)).await
}

/// Rows with a time (`at`) go away by themselves after a month.
pub async fn keep_a_month(rows: &Collection<Document>) -> mongodb::error::Result<()> {
    let gone = IndexOptions::builder()
        .expire_after(Duration::from_secs(KEPT_SECONDS))
        .build();
    let by_time = IndexModel::builder()
        .keys(doc! { "at": 1 })
        .options(gone)
        .build();
    rows.create_index(by_time).await?;
    Ok(())
}

fn whole(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn is_portal(id: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    !id.is_empty() && id.len() <= 40 && id.chars().all(plain)
}

/// Adds what a portal told to its five minutes, once however often the event comes.
pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let told = ev.kind == format!("{}.{TOLD}", ev.source) && ev.actor == PLATFORM;
    if !told || !is_portal(&ev.source) {
        return Ok(());
    }
    let (Some(at), Ok(sums)) = (
        ev.data["at"].as_i64(),
        serde_json::from_value::<Sums>(ev.data["sums"].clone()),
    ) else {
        return Ok(());
    };
    let slot = at.div_euclid(SLOT_MS) * SLOT_MS;
    let mut more = Document::new();
    let mut most = Document::new();
    for part in ["all".to_owned(), format!("portals.{}", ev.source)] {
        more.insert(format!("{part}.requests"), whole(sums.requests));
        more.insert(format!("{part}.failed"), whole(sums.failed));
        more.insert(format!("{part}.ms"), whole(sums.ms));
        for (i, n) in sums.steps.iter().enumerate().filter(|(_, n)| **n > 0) {
            more.insert(format!("{part}.s{i}"), whole(*n));
        }
        most.insert(format!("{part}.longest"), whole(sums.longest));
    }
    let change = doc! {
        "$inc": more, "$max": most, "$push": { "heard": &ev.id },
        "$setOnInsert": { "at": DateTime::from_millis(slot) },
    };
    let once = doc! { "_id": slot, "heard": { "$ne": &ev.id } };
    match rows(&records.db)
        .update_one(once, change)
        .upsert(true)
        .await
    {
        // The row is there and already has it.
        Err(e) if e.to_string().contains("E11000") => Ok(()),
        done => Ok(done.map(drop)?),
    }
}

fn sums_of(d: &Document) -> Sums {
    let n = |k: &str| d.get_i64(k).map_or(0, |n| u64::try_from(n).unwrap_or(0));
    let mut steps = [0; STEPS.len() + 1];
    for (i, step) in steps.iter_mut().enumerate() {
        *step = n(&format!("s{i}"));
    }
    Sums {
        requests: n("requests"),
        failed: n("failed"),
        ms: n("ms"),
        longest: n("longest"),
        steps,
    }
}

fn shown(s: &Sums) -> Value {
    json!({ "requests": s.requests, "failed": s.failed, "averageMs": s.average(), "p95Ms": s.within(95), "longestMs": s.longest })
}

/// The last `days`: all together, a point for every `span` milliseconds, and each portal, the busiest first.
pub async fn history(db: &Database, days: i64, span: i64) -> mongodb::error::Result<Value> {
    let since = DateTime::from_millis(now_ms() - days * DAY_MS);
    let mut found = rows(db)
        .find(doc! { "at": { "$gte": since } })
        .projection(doc! { "heard": 0 })
        .await?;
    let mut total = Sums::default();
    let mut points: BTreeMap<i64, Sums> = BTreeMap::new();
    let mut portals: BTreeMap<String, Sums> = BTreeMap::new();
    while let Some(row) = found.try_next().await? {
        let at = row.get_datetime("at").map_or(0, |d| d.timestamp_millis());
        if let Ok(all) = row.get_document("all") {
            let all = sums_of(all);
            total.add(&all);
            let point = points.entry(at.div_euclid(span) * span).or_default();
            point.add(&all);
        }
        for (name, part) in row.get_document("portals").into_iter().flatten() {
            if let Some(part) = part.as_document() {
                portals.entry(name.clone()).or_default().add(&sums_of(part));
            }
        }
    }
    let mut portals: Vec<(String, Sums)> = portals.into_iter().collect();
    portals.sort_by_key(|(_, s)| std::cmp::Reverse(s.requests));
    let named = |name: String, s: &Sums| {
        let mut row = shown(s);
        row["name"] = json!(name);
        row
    };
    let point = |(at, s): (i64, Sums)| {
        let mut row = shown(&s);
        row["at"] = json!(format(at));
        row
    };
    Ok(json!({
        "total": shown(&total), "points": points.into_iter().map(point).collect::<Vec<_>>(),
        "portals": portals.into_iter().map(|(n, s)| named(n, &s)).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::world_with;
    use axum::http::Method;

    #[tokio::test]
    async fn the_portals_add_up_and_each_event_counts_once() {
        let w = world_with(crate::Tech::default(), true).await;
        let mut fast = Sums::default();
        fast.count(8, false);
        fast.count(8, false);
        let mut slow = Sums::default();
        slow.count(900, true);
        let told = |portal: &str, sums: &Sums, by: &str| {
            let data = json!({ "at": now_ms(), "sums": sums });
            Envelope::new(&format!("{portal}.{TOLD}"), portal, PLATFORM, by, 0, data)
        };
        let twice = told("crm", &fast, PLATFORM);
        w.h.send(twice.clone()).await;
        heard(&w.h.records, &twice).await.unwrap();
        w.h.send(told("finance", &slow, PLATFORM)).await;
        w.h.send(told("finance", &slow, "somebody@acme.com")).await;
        heard(&w.h.records, &told("a.b", &slow, PLATFORM))
            .await
            .unwrap();
        let mut broken = told("hr", &slow, PLATFORM);
        broken.data = json!({ "at": "now" });
        heard(&w.h.records, &broken).await.unwrap();
        let r = w
            .ok(&w.root, Method::GET, "/server/traffic?days=1", None)
            .await;
        assert_eq!(
            r["total"],
            json!({ "requests": 3, "failed": 1, "averageMs": 305, "p95Ms": 900, "longestMs": 900 })
        );
        assert_eq!(r["portals"][0]["name"], "crm");
        assert_eq!(
            (
                &r["portals"][1]["failed"],
                r["portals"].as_array().unwrap().len()
            ),
            (&json!(1), 2)
        );
        assert_eq!(r["points"][0]["requests"], 3);
        w.h.drop().await;
    }
}
