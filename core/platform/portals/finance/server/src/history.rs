//! Who changed what, when, from what to what. Finance listens to its own record events and keeps one line per change
//! (`_history`), with each field's value before and after. Account details keep no values, only that they changed.

use crate::locks::is_duplicate;
use crate::rules::is_day;
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, Regex, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::calendar::add_days;
use portal_engine::def::{Field, FieldType};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const HISTORY: &str = "_history";
/// The last known values of each record, to say what a change replaced.
const LAST: &str = "_history_last";

/// The records whose changes are kept, by area of the portal.
const AREAS: &[(&str, &[&str])] = &[
    (
        "in",
        &["payments", "refunds", "failed-payments", "invoices"],
    ),
    (
        "out",
        &[
            "payouts",
            "withdrawals",
            "transfers",
            "payroll",
            "salaries",
            "rentals",
            "rental-items",
        ],
    ),
    (
        "expenses",
        &["ledger", "expenses", "expense-options", "budgets"],
    ),
    ("settings", &["settings", "alert-rules", DOCUMENTS]),
];
/// The document settings are not records; [`note`] writes their lines.
pub const DOCUMENTS: &str = "documents";

/// Fields whose content is made for programs.
const SILENT: &[&str] = &[
    "items",
    "taxBreakdown",
    "issuer",
    "log",
    "breakdown",
    "refunds",
];

fn modules() -> impl Iterator<Item = &'static str> {
    AREAS.iter().flat_map(|(_, m)| m.iter().copied())
}

pub fn bindings() -> impl Iterator<Item = String> {
    modules()
        .filter(|m| *m != DOCUMENTS)
        .map(|m| format!("finance.{m}.*"))
}

pub async fn ensure_indexes(records: &Records) -> ApiResult<()> {
    records
        .db
        .collection::<Document>(HISTORY)
        .create_indexes([
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "at": -1 })
                .build(),
            IndexModel::builder()
                .keys(doc! { "orgId": 1, "record": 1, "at": -1 })
                .build(),
        ])
        .await?;
    Ok(())
}

/// A value as people read it: an option's label, text cut short.
fn readable(f: &Field, v: Option<&Value>) -> Value {
    match v {
        Some(Value::String(s)) => {
            let shown = f
                .options
                .iter()
                .find(|o| o.value == *s)
                .map_or(s.as_str(), |o| o.label.as_str());
            if shown.chars().count() > 200 {
                json!(format!("{}…", shown.chars().take(200).collect::<String>()))
            } else {
                json!(shown)
            }
        }
        Some(v @ (Value::Number(_) | Value::Bool(_))) => v.clone(),
        Some(Value::Array(a)) if a.iter().all(Value::is_string) => {
            let all: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
            json!(all.join(", "))
        }
        Some(Value::Null) | None => Value::Null,
        Some(_) => json!("…"),
    }
}

/// The fields that changed, with what they were and are.
fn changes_of(fields: &[Field], before: &Map<String, Value>, data: &Value) -> Vec<Value> {
    let now = data.get("values").and_then(Value::as_object);
    let changed = data.get("changed").and_then(Value::as_array);
    changed
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        // It only says when the status changed, which the line itself says.
        .filter(|key| *key != "statusAt")
        .filter_map(|key| fields.iter().find(|f| f.key == key))
        .map(|f| {
            let money = f.kind == FieldType::Currency;
            if f.private || SILENT.contains(&f.key.as_str()) {
                return json!({ "label": f.label, "hidden": true });
            }
            json!({
                "label": f.label, "money": money, "from": readable(f, before.get(&f.key)),
                "to": readable(f, now.and_then(|v| v.get(&f.key))),
            })
        })
        .collect()
}

struct Line<'a> {
    id: &'a str,
    org: &'a str,
    module: &'a str,
    record: &'a str,
    title: &'a str,
    action: &'a str,
    by: &'a str,
    at: DateTime,
    changes: Vec<Value>,
}

async fn put(records: &Records, l: Line<'_>) -> ApiResult<bool> {
    let row = doc! {
        "_id": l.id, "orgId": l.org, "module": l.module, "record": l.record, "title": l.title,
        "action": l.action, "by": l.by, "at": l.at, "changes": json!(l.changes).to_string(),
    };
    match records
        .db
        .collection::<Document>(HISTORY)
        .insert_one(row)
        .await
    {
        Ok(_) => Ok(true),
        Err(e) if is_duplicate(&e) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Writes a line for a change of the document settings.
pub async fn note(records: &Records, org: &str, by: &str, changes: Vec<Value>) -> ApiResult<()> {
    note_as(records, org, by, "Invoice settings", changes).await
}

/// Writes a line for one change and why it was made.
pub async fn note_why(
    records: &Records,
    org: &str,
    by: &str,
    title: &str,
    change: Value,
    why: &str,
) -> ApiResult<()> {
    let why = json!({ "label": "Why", "from": null, "to": why.trim() });
    note_as(records, org, by, title, vec![change, why]).await
}

/// Writes a line for a change that is not a record's: settings, a payee's cycle, who may only read.
pub async fn note_as(
    records: &Records,
    org: &str,
    by: &str,
    title: &str,
    changes: Vec<Value>,
) -> ApiResult<()> {
    let id = portal_engine::seal::token(16);
    put(
        records,
        Line {
            id: &id,
            org,
            module: DOCUMENTS,
            record: DOCUMENTS,
            title,
            action: "updated",
            by,
            at: DateTime::now(),
            changes,
        },
    )
    .await
    .map(|_| ())
}

/// Keeps the line of one of Finance's own record events. The same event again changes nothing.
pub async fn keep(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let mut parts = ev.kind.splitn(3, '.');
    let (Some(source), Some(module), Some(action)) = (parts.next(), parts.next(), parts.next())
    else {
        return Ok(());
    };
    let id = ev
        .data
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if source != records.def.id
        || ev.source != records.def.id
        || id.is_empty()
        || !modules().any(|m| m == module)
    {
        return Ok(());
    }
    let last: Collection<Document> = records.db.collection(LAST);
    let key = format!("{}|{module}|{id}", ev.org_id);
    let before: Map<String, Value> = last
        .find_one(doc! { "_id": &key })
        .await?
        .and_then(|d| serde_json::from_str(d.get_str("values").ok()?).ok())
        .unwrap_or_default();
    let def = records.def_for(&ev.org_id);
    let fields = def
        .modules
        .iter()
        .find(|m| m.id == module)
        .map_or(&[][..], |m| m.fields.as_slice());
    let title = ev
        .data
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let new = put(
        records,
        Line {
            id: &ev.id,
            org: &ev.org_id,
            module,
            record: id,
            title,
            action,
            by: &ev.actor,
            at: DateTime::parse_rfc3339_str(&ev.occurred_at).unwrap_or_else(|_| DateTime::now()),
            changes: changes_of(fields, &before, &ev.data),
        },
    )
    .await?;
    if new {
        let mut values = ev.data.get("values").cloned().unwrap_or(json!({}));
        if let Some(v) = values.as_object_mut() {
            v.retain(|k, _| {
                !SILENT.contains(&k.as_str()) && !fields.iter().any(|f| f.key == *k && f.private)
            });
        }
        last.update_one(
            doc! { "_id": &key },
            doc! { "$set": { "orgId": &ev.org_id, "values": values.to_string() } },
        )
        .upsert(true)
        .await?;
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryQuery {
    /// in (money in), out (money out), expenses or settings; empty for all.
    pub area: String,
    /// One module: payments, withdrawals, invoices, …
    pub module: String,
    /// The id of one record.
    pub record: String,
    /// Words of the record's title or of who did it.
    pub q: String,
    /// First day, `YYYY-MM-DD`.
    pub from: String,
    /// Last day, `YYYY-MM-DD`.
    pub to: String,
    /// From 1.
    pub page: u64,
    /// At most 100.
    pub page_size: i64,
}

/// One page of the history, newest first.
pub async fn list(records: &Records, org: &str, q: &HistoryQuery) -> ApiResult<Value> {
    let mut filter = doc! { "orgId": org };
    if !q.area.is_empty() {
        let (_, of) = AREAS
            .iter()
            .find(|(a, _)| *a == q.area)
            .ok_or_else(|| ApiError::bad_request("Choose in, out, expenses or settings."))?;
        filter.insert("module", doc! { "$in": of.to_vec() });
    }
    if !q.module.is_empty() {
        filter.insert("module", &q.module);
    }
    if !q.record.is_empty() {
        filter.insert("record", &q.record);
    }
    let words = q.q.trim();
    if !words.is_empty() {
        let like = Regex {
            pattern: regex::escape(words),
            options: "i".into(),
        };
        filter.insert(
            "$or",
            vec![doc! { "title": like.clone() }, doc! { "by": like }],
        );
    }
    let day = |d: &str| DateTime::parse_rfc3339_str(format!("{d}T00:00:00Z")).ok();
    let mut at = Document::new();
    if let Some(from) = day(&q.from).filter(|_| is_day(&q.from)) {
        at.insert("$gte", from);
    }
    if is_day(&q.to)
        && let Some(to) = day(&add_days(&q.to, 1))
    {
        at.insert("$lt", to);
    }
    if !at.is_empty() {
        filter.insert("at", at);
    }
    let coll: Collection<Document> = records.db.collection(HISTORY);
    let size = if q.page_size <= 0 {
        25
    } else {
        q.page_size.min(100)
    };
    let total = coll.count_documents(filter.clone()).await?;
    let rows: Vec<Document> = coll
        .find(filter)
        .sort(doc! { "at": -1, "_id": 1 })
        .skip(
            q.page
                .max(1)
                .saturating_sub(1)
                .saturating_mul(size.unsigned_abs()),
        )
        .limit(size)
        .await?
        .try_collect()
        .await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|d| {
            let s = |k: &str| d.get_str(k).unwrap_or_default();
            let name = records.module(s("module")).map_or("Invoice settings", |m| m.singular.as_str());
            json!({
                "id": s("_id"), "module": s("module"), "moduleName": name, "record": s("record"), "title": s("title"),
                "action": s("action"), "by": s("by"),
                "at": d.get_datetime("at").ok().and_then(|t| t.try_to_rfc3339_string().ok()),
                "changes": serde_json::from_str::<Value>(s("changes")).unwrap_or_else(|_| json!([])),
            })
        })
        .collect();
    Ok(json!({ "items": items, "total": total }))
}
