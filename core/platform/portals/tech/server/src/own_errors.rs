//! What breaks in DashApp's own portals, for its platform team: every portal tells of errors on its pages
//! (`<portal>.screen-errors.created`) and in its server (`<portal>.server-errors.created`). Tech counts them per
//! portal, error and day for 30 days, without the stack or the person; the whole error is in Logs.

use crate::clock::{DAY_MS, day_of, day_start, format, now_ms, parse};
use crate::monitors::{kept_for, whole};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::catalog::catalog;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::links::token_hash;
use portal_engine::records::Records;
use portal_engine::screen_errors;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const ERRORS: &str = "tech_own_errors";
/// Events counted already: one may arrive twice.
const HEARD: &str = "tech_own_heard";
pub const BINDINGS: [&str; 2] = ["*.screen-errors.created", "*.server-errors.created"];
const DAYS: i64 = 30;
const MOST: usize = 10;

fn table(records: &Records) -> Collection<Document> {
    records.db.collection(ERRORS)
}

pub async fn ensure_indexes(db: &Database) -> mongodb::error::Result<()> {
    let days = u64::try_from(DAYS).unwrap_or_default();
    let by_day = IndexModel::builder().keys(doc! { "day": -1 }).build();
    db.collection::<Document>(ERRORS)
        .create_indexes([kept_for(doc! { "start": 1 }, days + 1), by_day])
        .await?;
    db.collection::<Document>(HEARD)
        .create_index(kept_for(doc! { "at": 1 }, 7))
        .await?;
    Ok(())
}

pub async fn heard(records: &Records, ev: &Envelope) -> ApiResult<()> {
    if !screen_errors::is_report(&ev.kind, &ev.source) {
        return Ok(());
    }
    let once = doc! { "_id": &ev.id };
    let row = doc! { "$setOnInsert": { "at": DateTime::now() } };
    let heard: Collection<Document> = records.db.collection(HEARD);
    let first = heard.update_one(once, row).upsert(true).await?;
    if first.upserted_id.is_none() {
        return Ok(());
    }
    let at = parse(&ev.occurred_at).unwrap_or_else(now_ms);
    let day = day_of(at);
    let side = if ev.kind.ends_with(".server-errors.created") {
        "server"
    } else {
        "page"
    };
    let errors = ev.data["values"]["errors"].as_array().into_iter().flatten();
    for e in errors.take(MOST) {
        let cut = |key: &str, max: usize| -> String {
            let text = e[key].as_str().unwrap_or_default().trim();
            text.chars().take(max).collect()
        };
        let (name, message, page) = (cut("name", 120), cut("message", 300), cut("page", 200));
        let component = cut("component", 120);
        if name.is_empty() && message.is_empty() {
            continue;
        }
        let print = token_hash(&format!(
            "{}|{side}|{name}|{message}|{page}|{component}",
            ev.source
        ));
        let start = DateTime::from_millis(day_start(&day).unwrap_or_default());
        let first = doc! { "portal": &ev.source, "side": side, "name": name, "message": message, "page": page, "component": component, "print": &print, "day": &day, "start": start };
        let last = doc! { "release": cut("release", 80), "last": DateTime::from_millis(at) };
        table(records)
            .update_one(
                doc! { "_id": format!("{print}:{day}") },
                doc! { "$inc": { "count": 1_i64 }, "$setOnInsert": first, "$set": last },
            )
            .upsert(true)
            .await?;
    }
    Ok(())
}

/// The errors of the last `days` days: how many per day and per portal, and the ones that happen most.
pub async fn overview(records: &Records, days: i64) -> ApiResult<Value> {
    let days = days.clamp(1, DAYS);
    let now = now_ms();
    let from = day_of(now - (days - 1) * DAY_MS);
    let rows: Vec<Document> = table(records)
        .find(doc! { "day": { "$gte": &from } })
        .await?
        .try_collect()
        .await?;
    let mut per_day: BTreeMap<String, i64> =
        (0..days).map(|n| (day_of(now - n * DAY_MS), 0)).collect();
    let mut per_portal: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    let mut same: BTreeMap<String, (i64, &Document)> = BTreeMap::new();
    for d in &rows {
        let word = |k: &str| d.get_str(k).unwrap_or_default().to_owned();
        let n = whole(d, "count");
        *per_day.entry(word("day")).or_default() += n;
        let portal = per_portal.entry(word("portal")).or_default();
        if word("side") == "server" {
            portal.1 += n;
        } else {
            portal.0 += n;
        }
        let one = same.entry(word("print")).or_insert((0, d));
        one.0 += n;
        if whole(d, "last") > whole(one.1, "last") {
            one.1 = d;
        }
    }
    let name = |id: &str| {
        let app = catalog().apps.iter().find(|a| a.id == id);
        app.map_or_else(|| id.to_owned(), |a| a.name.clone())
    };
    let mut portals: Vec<Value> = per_portal
        .iter()
        .map(|(id, (page, server))| json!({ "name": name(id), "page": page, "server": server }))
        .collect();
    portals.sort_by_key(|p| {
        std::cmp::Reverse(p["page"].as_i64().unwrap_or(0) + p["server"].as_i64().unwrap_or(0))
    });
    let mut top: Vec<(i64, &Document)> = same.into_values().collect();
    top.sort_by_key(|(n, d)| std::cmp::Reverse((*n, whole(d, "last"))));
    let top: Vec<Value> = top
        .iter()
        .take(20)
        .map(|(n, d)| {
            let word = |k: &str| d.get_str(k).unwrap_or_default();
            json!({ "id": word("print"), "portal": name(word("portal")), "side": word("side"), "name": word("name"), "message": word("message"),
                "page": word("page"), "release": word("release"), "count": n, "last": format(whole(d, "last")) })
        })
        .collect();
    let total: i64 = per_day.values().sum();
    let per_day: Vec<Value> = per_day
        .into_iter()
        .map(|(day, count)| json!({ "day": day, "count": count }))
        .collect();
    Ok(json!({ "total": total, "days": per_day, "portals": portals, "top": top }))
}
