//! What happens in the organization's other portals, counted per day. Every record another portal creates, changes or
//! deletes arrives as an event; this adds it to small daily totals (`_activity_days`), so a chart of a year reads a few
//! hundred documents and never a record. Only what a portal described as not private is counted: how many, by choice
//! fields (a stage, a category, whose record it is), and sums of its number fields. No title, name or text is kept.
//!
//! One document per organization, day, module, field and value. The one without a field is the module's own total.

use crate::period::{DAY_MS, Window, bucket_of_day, day_key, parse_instant, series_from_days};
use crate::settings;
use crate::store;
use futures::TryStreamExt;
use mongodb::Database;
use mongodb::bson::{Bson, Document, doc};
use portal_engine::def::FieldType;
use portal_engine::definitions::ModuleInfo;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::HashMap;

pub const DAYS: &str = "_activity_days";
/// Choice fields counted per module; more than any has that people would chart.
const MAX_FIELDS: usize = 16;
const MAX_VALUE: usize = 120;
/// The most daily totals one reading takes.
const MAX_DAYS: i64 = 200_000;

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, DAYS)
        .create_indexes([
            store::index(
                doc! { "orgId": 1, "portal": 1, "module": 1, "field": 1, "day": 1 },
                false,
            ),
            store::index(doc! { "orgId": 1, "day": 1, "field": 1 }, false),
        ])
        .await
        .map(|_| ())
}

/// The fields a module's records are counted by: its choices, yes or no, whether a file is attached, and whose record it is.
pub fn countable(m: &ModuleInfo) -> Vec<&str> {
    m.fields
        .iter()
        .filter(|f| !f.private)
        .filter(|f| {
            matches!(
                f.kind,
                FieldType::Select | FieldType::Boolean | FieldType::File
            ) || m.owner.as_deref() == Some(f.key.as_str())
        })
        .map(|f| f.key.as_str())
        .take(MAX_FIELDS)
        .collect()
}

fn as_key(v: &Value) -> Option<String> {
    match v {
        Value::Bool(b) => Some(if *b { "yes" } else { "no" }.to_owned()),
        Value::String(s) if !s.trim().is_empty() => {
            Some(s.trim().chars().take(MAX_VALUE).collect())
        }
        _ => None,
    }
}

/// A file field counts as yes when a file is attached and as no when none is: what the file is stays unknown.
fn file_key(v: Option<&Value>) -> String {
    let filled = match v {
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::String(s)) => !s.trim().is_empty(),
        _ => false,
    };
    if filled { "yes" } else { "no" }.to_owned()
}

/// What one record event adds: per (field, value), the counters to raise.
pub fn additions(
    m: &ModuleInfo,
    what: &str,
    values: &Map<String, Value>,
    changed: &[&str],
) -> Vec<(String, String, Document)> {
    let numbers: Vec<(&str, f64)> = m
        .fields
        .iter()
        .filter(|f| !f.private && f.kind.is_numeric())
        .filter_map(|f| Some((f.key.as_str(), values.get(&f.key)?.as_f64()?)))
        .collect();
    let mut own = doc! { what: 1_i64 };
    let mut rows = Vec::new();
    let created = what == "created";
    if what == "deleted" {
        return vec![(String::new(), String::new(), own)];
    }
    for (key, n) in &numbers {
        if created {
            own.insert(format!("createdSum.{key}"), *n);
        }
        // A number counts towards the average each time it is entered or changed.
        if created || changed.contains(key) {
            own.insert(format!("enteredSum.{key}"), *n);
            own.insert(format!("entered.{key}"), 1_i64);
        }
    }
    rows.push((String::new(), String::new(), own));
    for field in countable(m) {
        let is_file = m
            .fields
            .iter()
            .any(|f| f.key == field && f.kind == FieldType::File);
        let value = if is_file {
            Some(file_key(values.get(field)))
        } else {
            values.get(field).and_then(as_key)
        };
        let Some(value) = value else {
            continue;
        };
        if !created && !changed.contains(&field) {
            continue;
        }
        let mut inc = doc! { "reached": 1_i64 };
        if created {
            inc.insert("created", 1_i64);
        }
        for (key, n) in &numbers {
            inc.insert(format!("reachedSum.{key}"), *n);
            if created {
                inc.insert(format!("createdSum.{key}"), *n);
            }
        }
        rows.push((field.to_owned(), value, inc));
    }
    rows
}

/// Adds one event of another portal to its day. Anything that is not a record, or of a module nobody described, is
/// left out: what is not known counts as private.
pub async fn count(records: &Records, ev: &Envelope) -> Result<(), String> {
    let parts: Vec<&str> = ev.kind.split('.').collect();
    let [portal, module, what @ ("created" | "updated" | "deleted")] = parts[..] else {
        return Ok(());
    };
    if ev.org_id.is_empty() || ev.source != portal || portal == records.def.id {
        return Ok(());
    }
    let book = records.definitions();
    let Some(m) = book.module(portal, module).filter(|m| !m.admin_only) else {
        return Ok(());
    };
    let none = Map::new();
    let values = ev.data["values"].as_object().unwrap_or(&none);
    let changed: Vec<&str> = ev.data["changed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let db = &records.db;
    let org = &ev.org_id;
    let failed = |e: mongodb::error::Error| e.to_string();
    let offset = settings::offset_for(db, org).await.map_err(failed)?;
    let at = parse_instant(&ev.occurred_at).unwrap_or_else(store::now);
    let day = day_key(at, offset);
    for (field, value, inc) in additions(m, what, values, &changed) {
        let id = [org.as_str(), &day, portal, module, &field, &value].join("|");
        let row = doc! { "orgId": org, "day": &day, "portal": portal, "module": module, "field": &field, "value": &value };
        store::coll(db, DAYS)
            .update_one(
                doc! { "_id": id },
                doc! { "$inc": inc, "$setOnInsert": row },
            )
            .upsert(true)
            .await
            .map_err(failed)?;
    }
    Ok(())
}

/// The first day anything was counted: figures from before it are not known, which is not zero.
pub async fn since(db: &Database, org: &str) -> Result<Option<String>, mongodb::error::Error> {
    let first = store::coll(db, DAYS)
        .find_one(doc! { "orgId": org })
        .sort(doc! { "day": 1 })
        .await?;
    Ok(first.map(|d| store::s(&d, "day")))
}

/// The whole days of the period and of the compared one, each first and last included. The last 7 days end today.
pub fn spans(w: &Window) -> [(String, String); 2] {
    [(w.from, w.to), (w.prev_from, w.prev_to)].map(|(from, to)| {
        let first = day_key(from + DAY_MS - 1, w.offset);
        let last = day_key(to - 1, w.offset);
        (first.min(last.clone()), last)
    })
}

/// The chart's buckets that hold whole days of the period.
pub fn buckets(w: &Window) -> Vec<String> {
    let first = bucket_of_day(&spans(w)[0].0, w.granularity);
    w.buckets.iter().filter(|b| **b >= first).cloned().collect()
}

/// What is added up: `created`, `createdSum.value`, `reached`…, and for an average what it is divided by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counter {
    pub total: String,
    pub divided_by: Option<String>,
}

impl Counter {
    pub fn of(total: impl Into<String>) -> Self {
        Self {
            total: total.into(),
            divided_by: None,
        }
    }
}

/// Which daily totals are read: a module's own (no field), one value of a field, or every value of it.
#[derive(Debug, Clone, Copy)]
pub struct Slot<'a> {
    pub portal: &'a str,
    pub module: &'a str,
    pub field: &'a str,
    pub value: Option<&'a str>,
}

/// One value's share of a figure, now and in the compared period.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Part {
    pub key: String,
    pub label: String,
    pub value: f64,
    pub previous: f64,
}

/// A reading of the daily totals; None where nothing was counted yet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Totals {
    pub value: Option<f64>,
    pub previous: Option<f64>,
    pub series: Vec<f64>,
    /// Per value of the field, largest first.
    pub parts: Vec<Part>,
}

fn at_path(d: &Document, path: &str) -> f64 {
    let (first, rest) = path.split_once('.').unwrap_or((path, ""));
    let v = if rest.is_empty() {
        d.get(first)
    } else {
        d.get_document(first).ok().and_then(|x| x.get(rest))
    };
    match v {
        Some(Bson::Double(n)) => *n,
        Some(Bson::Int64(n)) => *n as f64,
        Some(Bson::Int32(n)) => f64::from(*n),
        _ => 0.0,
    }
}

pub async fn read(
    db: &Database,
    org: &str,
    slot: Slot<'_>,
    counter: &Counter,
    w: &Window,
    since: Option<&str>,
) -> Result<Totals, mongodb::error::Error> {
    let [now, before] = spans(w);
    let Some(since) = since else {
        return Ok(Totals {
            series: vec![0.0; buckets(w).len()],
            ..Totals::default()
        });
    };
    let mut f = doc! {
        "orgId": org, "portal": slot.portal, "module": slot.module, "field": slot.field,
        "$or": [
            { "day": { "$gte": &now.0, "$lte": &now.1 } },
            { "day": { "$gte": &before.0, "$lte": &before.1 } },
        ],
    };
    if let Some(v) = slot.value {
        f.insert("value", v);
    }
    let rows: Vec<Document> = store::coll(db, DAYS)
        .find(f)
        .limit(MAX_DAYS)
        .await?
        .try_collect()
        .await?;
    let inside = |d: &str, s: &(String, String)| d >= s.0.as_str() && d <= s.1.as_str();
    let mut sums = [(0.0, 0.0); 2];
    let mut per_day: Vec<(String, f64, f64)> = Vec::new();
    let mut parts: HashMap<String, (f64, f64)> = HashMap::new();
    for d in &rows {
        let day = store::s(d, "day");
        let n = at_path(d, &counter.total);
        let by = counter.divided_by.as_ref().map_or(0.0, |p| at_path(d, p));
        let part = parts.entry(store::s(d, "value")).or_default();
        if inside(&day, &now) {
            sums[0].0 += n;
            sums[0].1 += by;
            part.0 += n;
            per_day.push((day.clone(), n, by));
        }
        // A year ago may lie inside a long period, so a day can count in both.
        if inside(&day, &before) {
            sums[1].0 += n;
            sums[1].1 += by;
            part.1 += n;
        }
    }
    let figure = |(total, by): (f64, f64)| match counter.divided_by {
        Some(_) => (by > 0.0).then_some(total / by),
        None => Some(total),
    };
    let shown = Window {
        buckets: buckets(w),
        ..w.clone()
    };
    let total = series_from_days(per_day.iter().map(|(d, n, _)| (d.as_str(), *n)), &shown);
    let series = if counter.divided_by.is_some() {
        let by = series_from_days(per_day.iter().map(|(d, _, by)| (d.as_str(), *by)), &shown);
        let each = total.iter().zip(by);
        each.map(|(n, by)| if by > 0.0 { n / by } else { 0.0 })
            .collect()
    } else {
        total
    };
    let mut list: Vec<Part> = parts
        .into_iter()
        .filter(|(k, (a, b))| !k.is_empty() && (*a != 0.0 || *b != 0.0))
        .map(|(key, (value, previous))| Part {
            label: key.clone(),
            key,
            value,
            previous,
        })
        .collect();
    list.sort_by(|a, b| b.value.total_cmp(&a.value).then(a.key.cmp(&b.key)));
    Ok(Totals {
        value: figure(sums[0]).filter(|_| since <= now.1.as_str()),
        // Counting that began inside the compared period has only a part of it.
        previous: figure(sums[1]).filter(|_| since <= before.0.as_str()),
        series,
        parts: list,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::period::last_days;
    use serde_json::json;

    fn deals() -> ModuleInfo {
        serde_json::from_value(json!({
            "id": "deals", "name": "Deals", "singular": "Deal", "titleField": "name", "adminOnly": false, "owner": "owner",
            "fields": [
                { "key": "name", "label": "Name", "type": "text", "private": false },
                { "key": "stage", "label": "Stage", "type": "select", "private": false, "options": [{ "value": "won", "label": "Won" }] },
                { "key": "value", "label": "Value", "type": "currency", "private": false },
                { "key": "margin", "label": "Margin", "type": "number", "private": true },
                { "key": "secret", "label": "Secret", "type": "select", "private": true },
                { "key": "urgent", "label": "Urgent", "type": "boolean", "private": false },
                { "key": "owner", "label": "Owner", "type": "email", "private": false },
            ],
        }))
        .unwrap()
    }

    #[test]
    fn counts_a_record_by_what_is_not_private() {
        let values = json!({ "name": "Big one", "stage": "won", "value": 500, "margin": 80, "secret": "x", "urgent": true, "owner": "asha@acme.com" });
        let rows = additions(&deals(), "created", values.as_object().unwrap(), &[]);
        let keys: Vec<(&str, &str)> = rows.iter().map(|r| (r.0.as_str(), r.1.as_str())).collect();
        assert_eq!(
            keys,
            [
                ("", ""),
                ("stage", "won"),
                ("urgent", "yes"),
                ("owner", "asha@acme.com")
            ]
        );
        assert_eq!(rows[0].2.get_f64("createdSum.value"), Ok(500.0));
        assert_eq!(rows[0].2.get_i64("entered.value"), Ok(1));
        assert!(!rows.iter().any(|r| format!("{:?}", r.2).contains("margin")));
        assert!(!format!("{rows:?}").contains("Big one"));
    }

    #[test]
    fn a_file_counts_as_attached_or_not_and_nothing_more() {
        let claims: ModuleInfo = serde_json::from_value(json!({
            "id": "claims", "name": "Claims", "singular": "Claim", "titleField": "note", "adminOnly": false,
            "fields": [
                { "key": "note", "label": "Note", "type": "text", "private": false },
                { "key": "bill", "label": "Bill", "type": "file", "private": false },
                { "key": "proof", "label": "Proof", "type": "file", "private": true },
            ],
        }))
        .unwrap();
        let rows = |v: Value, what: &str, changed: &[&str]| {
            let rows = additions(&claims, what, v.as_object().unwrap(), changed);
            rows.iter()
                .skip(1)
                .map(|r| (r.0.clone(), r.1.clone()))
                .collect::<Vec<_>>()
        };
        let bill = |v: &str| vec![("bill".to_owned(), v.to_owned())];
        assert_eq!(
            rows(
                json!({ "bill": { "id": "f1", "name": "Taxi.pdf" }, "proof": { "id": "f2" } }),
                "created",
                &[]
            ),
            bill("yes")
        );
        assert_eq!(
            rows(json!({ "bill": [{ "id": "f1" }] }), "created", &[]),
            bill("yes")
        );
        assert_eq!(rows(json!({ "note": "Taxi" }), "created", &[]), bill("no"));
        assert_eq!(rows(json!({ "bill": null }), "created", &[]), bill("no"));
        // Later: counted when the file was attached or taken away, never when something else changed.
        assert_eq!(
            rows(json!({ "bill": { "id": "f1" } }), "updated", &["bill"]),
            bill("yes")
        );
        assert!(rows(json!({ "bill": { "id": "f1" } }), "updated", &["note"]).is_empty());
        assert!(
            !format!(
                "{:?}",
                rows(
                    json!({ "bill": { "id": "f1", "name": "Taxi.pdf" } }),
                    "created",
                    &[]
                )
            )
            .contains("Taxi")
        );
    }

    #[test]
    fn a_change_counts_only_what_it_changed() {
        let values = json!({ "stage": "won", "value": 700, "urgent": false });
        let rows = additions(&deals(), "updated", values.as_object().unwrap(), &["stage"]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].2, doc! { "updated": 1_i64 });
        assert_eq!(
            (
                rows[1].2.get_i64("reached"),
                rows[1].2.get_f64("reachedSum.value")
            ),
            (Ok(1), Ok(700.0))
        );
        assert!(!rows[1].2.contains_key("created"));
        let gone = additions(&deals(), "deleted", values.as_object().unwrap(), &[]);
        assert_eq!(gone[0].2, doc! { "deleted": 1_i64 });
    }

    #[test]
    fn whole_days_of_two_periods_never_overlap() {
        // 2026-12-12T12:00:00Z
        let w = last_days(7, 0, 1_797_076_800_000);
        let [now, before] = spans(&w);
        assert_eq!(now, ("2026-12-06".into(), "2026-12-12".into()));
        assert_eq!(before, ("2026-11-29".into(), "2026-12-05".into()));
        assert_eq!(buckets(&w).len(), 7);
    }
}
