//! What a call cost, in the carrier's own words. Carriers price a call some time after it ended, so each finished one
//! is asked about after two minutes, and again after ten minutes, an hour and a day while no price came. A call has
//! two lines (the agent's and the customer's): their prices are added up. The recording is looked for in the same
//! round, for connections that record: carriers have it some minutes after the call.

use crate::Integrations;
use crate::calls::logged;
use crate::carrier::{self, CallRecord};
use crate::dispatch::MODULE;
use crate::http::Ctx;
use crate::receipts::millis;
use crate::recordings;
use crate::store::{self, Conn};
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde_json::{Map, Value, json};
use std::time::Duration;

/// Which finished calls were asked about, and how often.
const ASKED: &str = "_call_costs";
const MINUTE_MS: i64 = 60_000;
/// How long after its start a call is asked about.
const TIMES: [i64; 4] = [
    2 * MINUTE_MS,
    10 * MINUTE_MS,
    60 * MINUTE_MS,
    1440 * MINUTE_MS,
];
const OLDEST: i64 = 2 * 1440 * MINUTE_MS;
const BATCH: i64 = 100;
/// The customer's line begins this soon after the agent's.
const APART: i64 = 10 * MINUTE_MS;

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    crate::webhooks::expires(db, ASKED).await
}

fn text(values: &Map<String, Value>, key: &str) -> String {
    let v = values.get(key).and_then(Value::as_str);
    v.unwrap_or_default().to_owned()
}

/// The price of both lines and its currency; nothing while the carrier has none for the first one.
fn total(lines: &[CallRecord], currency: &str) -> Option<(f64, String)> {
    let first = lines.first()?;
    let cost = first.cost?;
    let more: f64 = lines[1..].iter().filter_map(|l| l.cost).sum();
    let named = lines.iter().map(|l| l.currency.as_str());
    let named = named.into_iter().find(|c| !c.is_empty());
    let sum = ((cost + more) * 1e5).round() / 1e5;
    Some((sum, named.unwrap_or(currency).to_owned()))
}

/// Asks the carrier what one call cost.
async fn ask(
    ctx: &Ctx,
    conn: &Conn,
    values: &Map<String, Value>,
) -> Result<Option<(f64, String)>, String> {
    let call = [text(values, "callId"), text(values, "reference")];
    let id = match conn.provider.id.as_str() {
        // The reference names the request there, not the line.
        "plivo-voice" | "vobiz" => call[0].clone(),
        _ => call.into_iter().find(|c| !c.is_empty()).unwrap_or_default(),
    };
    if id.is_empty() {
        return Ok(None);
    }
    let mut lines = vec![carrier::line(ctx, conn, &id).await?];
    lines.extend(match conn.provider.id.as_str() {
        "twilio-voice" | "plivo-voice" => carrier::lines_of(ctx, conn, &id).await?,
        "vobiz" => {
            let began = millis(&json!(text(values, "sentAt"))).unwrap_or(0);
            let (rows, _) = carrier::records(ctx, conn, 0, &text(values, "recipient"), "").await?;
            let near = |r: &CallRecord| {
                let at = millis(&json!(r.at));
                r.id != id && at.is_some_and(|at| (at - began).abs() < APART)
            };
            rows.into_iter().filter(near).take(1).collect()
        }
        // One record for the whole call.
        _ => Vec::new(),
    });
    let usual = match conn.provider.id.as_str() {
        "vobiz" | "exotel" => "INR",
        _ => "USD",
    };
    Ok(total(&lines, usual))
}

/// Is it time to ask about this call, for its age?
async fn due(records: &Records, id: &str, age: i64) -> Result<bool, String> {
    let Some(nth) = TIMES.iter().rposition(|t| age >= *t) else {
        return Ok(false);
    };
    let mark = doc! { "_id": format!("{id}|{nth}"), "expireAt": crate::webhooks::expiry(Duration::from_secs(3 * 86_400)) };
    let coll = records.db.collection::<Document>(ASKED);
    match coll.insert_one(mark).await {
        Ok(_) => Ok(true),
        Err(e) if store::duplicate(&e) => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

async fn keep(
    records: &Records,
    org: &str,
    mut row: RecordView,
    news: Map<String, Value>,
) -> Result<RecordView, String> {
    let actor = Actor {
        email: "integrations@events".into(),
        hops: 0,
    };
    for _ in 0..5 {
        let mut values = row.values.clone();
        values.extend(news.clone());
        let done = records.update(org, MODULE, &row.id, &values, row.version, &actor);
        match done.await.map_err(|e| e.message)? {
            Outcome::Conflict(now) => row = now,
            Outcome::Done(now) => return Ok(now),
            Outcome::NotFound => break,
        }
    }
    Ok(row)
}

/// The connections that have their calls recorded.
async fn recording(records: &Records) -> Result<Vec<Bson>, String> {
    let which = doc! { "slot": "voice", "config.record_calls": "yes", "active": { "$ne": false } };
    let ids = store::coll(&records.db).distinct("_id", which).await;
    ids.map_err(|e| e.to_string())
}

/// Saves where the recording of a call can be heard, once the carrier has it.
async fn listen(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    row: RecordView,
) -> Result<(), String> {
    let call = [text(&row.values, "callId"), text(&row.values, "reference")];
    let Some(id) = call.into_iter().find(|c| !c.is_empty()) else {
        return Ok(());
    };
    let found = recordings::find(&ext.ctx, conn, &id);
    match logged(records, conn, "recording of a call", found).await {
        Ok(Some(_)) => {
            if let Some(url) = crate::voice::recording_url(&row.id) {
                let news = Map::from_iter([("recordingUrl".to_owned(), json!(url))]);
                keep(records, &conn.org, row, news).await?;
            }
        }
        Ok(None) => {}
        Err(e) => {
            tracing::warn!(org = %conn.org, error = %e, "asking for the recording of a call failed");
        }
    }
    Ok(())
}

/// The schedule: finished calls without a price, or without the recording that was asked for.
pub async fn sweep(ext: &Integrations, records: &Records) -> Result<(), String> {
    let now = DateTime::now().timestamp_millis();
    let iso = |ms: i64| {
        let at = DateTime::from_millis(ms).try_to_rfc3339_string();
        at.unwrap_or_default()
    };
    let rows: Vec<Document> = records
        .coll(MODULE)
        .find(doc! { "deletedAt": Bson::Null, "values.channel": "call", "values.status": "completed",
            "$or": [{ "values.cost": Bson::Null }, { "values.recordingUrl": Bson::Null, "values.connectionId": { "$in": recording(records).await? } }],
            "values.sentAt": { "$gte": iso(now - OLDEST), "$lte": iso(now - TIMES[0]) } })
        .sort(doc! { "values.sentAt": -1 })
        .limit(BATCH)
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    for d in &rows {
        let row = RecordView::from_doc(d);
        let age = now - millis(&json!(text(&row.values, "sentAt"))).unwrap_or(now);
        if !due(records, &row.id, age).await? {
            continue;
        }
        let which = doc! { "_id": text(&row.values, "connectionId"), "org": d.get_str("orgId").unwrap_or_default(), "active": { "$ne": false } };
        let found = store::coll(&records.db).find_one(which).await;
        let found = found.map_err(|e| e.to_string())?;
        let Some(conn) = found.and_then(|d| store::open(&ext.vault, &d).ok()) else {
            continue;
        };
        if !carrier::has_records(&conn.provider.id) {
            continue;
        }
        let mut row = row;
        if row.values.get("cost").is_none_or(Value::is_null) {
            let price = ask(&ext.ctx, &conn, &row.values);
            match logged(records, &conn, "what a call cost", price).await {
                Ok(Some((cost, currency))) => {
                    let news = json!({ "cost": cost, "currency": currency });
                    let news = news.as_object().cloned().unwrap_or_default();
                    row = keep(records, &conn.org, row, news).await?;
                }
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!(org = %conn.org, error = %e, "asking what a call cost failed");
                }
            }
        }
        if recordings::wanted(&conn) && text(&row.values, "recordingUrl").is_empty() {
            listen(ext, records, &conn, row).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_lines_are_added_up() {
        let line = |cost: Option<f64>, currency: &str| CallRecord {
            cost,
            currency: currency.into(),
            ..CallRecord::default()
        };
        assert_eq!(total(&[], "INR"), None);
        assert_eq!(
            total(&[line(None, "USD"), line(Some(1.0), "")], "INR"),
            None
        );
        let both = [line(Some(0.1), ""), line(Some(0.2), "USD")];
        assert_eq!(total(&both, "INR"), Some((0.3, "USD".into())));
        assert_eq!(
            total(&[line(Some(0.4), "")], "INR"),
            Some((0.4, "INR".into()))
        );
    }
}
