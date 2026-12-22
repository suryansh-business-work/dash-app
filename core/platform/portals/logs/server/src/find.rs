//! Finding logs by any of their fields, and deleting the ones found. The pages, the exports, the deletes, the MCP tools
//! and the read feed all ask through [`query`], so what is counted on screen is exactly what a delete removes.
//!
//! A delete of everything a search found carries the moment of that search (`before`): logs that arrived later stay.

use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::calendar::day_number;
use portal_engine::def::{FieldType, Module};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::mcp::schemars;
use portal_engine::records::{ListQuery, RecordView, Records};

use crate::campaigns::{CAMPAIGNS, RECIPIENTS};
use serde::Deserialize;
use serde_json::{Value, json};

pub const LOGS: &str = "telemetry";
pub const MESSAGES: &str = "message-logs";
pub const PAYMENTS: &str = "payment-logs";
/// Rows one delete may name one by one; more go through a search.
const MAX_IDS: usize = 1000;
const MAX_FILTERS: usize = 20;
const DAY_MS: i64 = 86_400_000;

/// One filter of one field.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct Cond {
    /// The field's key, such as level, environment, app, page, errorName, userEmail or occurredAt.
    pub field: String,
    /// contains, eq, ne, in, gte, lte or between. Choices take eq, ne and in; times and numbers eq, gte, lte and between.
    pub op: String,
    /// The value to compare with. Times are a day (2026-12-31) or an instant (2026-12-31T09:30:00Z).
    pub value: String,
    /// The values of in, or the first and last of between.
    pub values: Vec<String>,
}

impl Cond {
    pub fn eq(field: &str, value: &str) -> Self {
        Self {
            field: field.into(),
            op: "eq".into(),
            value: value.into(),
            values: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Order {
    pub field: String,
    pub dir: String,
}

/// One page of a search: words anywhere in a log, and filters that all have to fit.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Search {
    pub q: String,
    pub filters: Vec<Cond>,
    pub sort: Option<Order>,
    pub page: u64,
    pub page_size: i64,
}

/// What to delete: these rows, or everything a search found at a moment.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wipe {
    pub ids: Vec<String>,
    pub q: String,
    pub filters: Vec<Cond>,
    /// The `at` of the search that counted them.
    pub before: Option<String>,
}

pub fn now_ms() -> i64 {
    DateTime::now().timestamp_millis()
}

pub fn iso(ms: i64) -> String {
    DateTime::from_millis(ms)
        .try_to_rfc3339_string()
        .unwrap_or_default()
}

pub fn instant(s: &str) -> Option<i64> {
    DateTime::parse_rfc3339_str(s.trim())
        .ok()
        .map(|d| d.timestamp_millis())
}

/// The logs of one module this portal searches and counts this way.
pub fn module<'a>(records: &'a Records, id: &str) -> ApiResult<&'a Module> {
    if [LOGS, MESSAGES, PAYMENTS, CAMPAIGNS, RECIPIENTS].contains(&id) {
        records.module(id)
    } else {
        Err(ApiError::not_found("There are no logs of that kind."))
    }
}

/// Text made safe to look for as it is written.
pub fn literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    for c in text.chars().take(200) {
        if c.is_ascii() && !c.is_ascii_alphanumeric() && !c.is_ascii_whitespace() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Something that happened from `from` until `to` (epoch milliseconds, to the second, both included), by the row's own
/// time `field`, or by when it was stored when it has none.
pub fn within(field: &str, from: Option<i64>, to: Option<i64>) -> Document {
    // Stored instants are text with or without a fraction; the first 19 characters order them all.
    let second = |ms: i64| iso(ms).chars().take(19).collect::<String>();
    let (mut own, mut stored) = (Document::new(), Document::new());
    if let Some(ms) = from {
        own.insert("$gte", second(ms));
        stored.insert("$gte", DateTime::from_millis(ms.div_euclid(1000) * 1000));
    }
    if let Some(ms) = to {
        let next = (ms.div_euclid(1000) + 1) * 1000;
        own.insert("$lt", second(next));
        stored.insert("$lt", DateTime::from_millis(next));
    }
    let path = format!("values.{field}");
    doc! { "$or": [{ &path: own }, { &path: Bson::Null, "createdAt": stored }] }
}

/// A day or an instant as epoch milliseconds: a day starts at midnight UTC, or ends there when `last`.
fn moment(s: &str, last: bool) -> ApiResult<i64> {
    if let Some(day) = day_number(s.trim()) {
        return Ok(day * DAY_MS + if last { DAY_MS - 1 } else { 0 });
    }
    instant(s).ok_or_else(|| {
        ApiError::bad_request("Use a day like 2026-12-31 or an instant like 2026-12-31T09:30:00Z.")
    })
}

fn condition(module: &Module, c: &Cond) -> ApiResult<Document> {
    let Some(field) = module.field(&c.field) else {
        return Err(ApiError::bad_request(format!(
            "{} have no field \"{}\".",
            module.name, c.field
        )));
    };
    let cannot = || {
        ApiError::bad_request(format!(
            "{} cannot be filtered with \"{}\".",
            field.label, c.op
        ))
    };
    let path = format!("values.{}", field.key);
    let op = c.op.as_str();
    let ends = || match c.values.as_slice() {
        [a, b] => Ok((a.as_str(), b.as_str())),
        _ => Err(ApiError::bad_request(format!(
            "{}: between takes a first and a last value.",
            field.label
        ))),
    };
    match field.kind {
        FieldType::Select => {
            let picked = if op == "in" {
                c.values.clone()
            } else {
                vec![c.value.clone()]
            };
            if let Some(bad) = picked.iter().find(|v| !field.has_option(v)) {
                return Err(ApiError::bad_request(format!(
                    "\"{bad}\" is not a choice of {}.",
                    field.label
                )));
            }
            match op {
                "eq" | "in" => Ok(doc! { path: { "$in": picked } }),
                "ne" => Ok(doc! { path: { "$nin": picked } }),
                _ => Err(cannot()),
            }
        }
        FieldType::Number | FieldType::Currency => {
            let number = |s: &str| {
                s.trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| {
                        ApiError::bad_request(format!("{} takes a number.", field.label))
                    })
            };
            match op {
                "eq" | "ne" | "gte" | "lte" => {
                    Ok(doc! { path: { format!("${op}"): number(&c.value)? } })
                }
                "between" => {
                    let (a, b) = ends()?;
                    Ok(doc! { path: { "$gte": number(a)?, "$lte": number(b)? } })
                }
                _ => Err(cannot()),
            }
        }
        FieldType::Datetime => {
            let (from, to) = match op {
                "gte" => (Some(moment(&c.value, false)?), None),
                "lte" => (None, Some(moment(&c.value, true)?)),
                "eq" => (
                    Some(moment(&c.value, false)?),
                    Some(moment(&c.value, true)?),
                ),
                "between" => {
                    let (a, b) = ends()?;
                    (Some(moment(a, false)?), Some(moment(b, true)?))
                }
                _ => return Err(cannot()),
            };
            Ok(within(&field.key, from, to))
        }
        _ => match op {
            "contains" => Ok(doc! { path: { "$regex": literal(c.value.trim()), "$options": "i" } }),
            "eq" => Ok(doc! { path: c.value.trim() }),
            "ne" => Ok(doc! { path: { "$ne": c.value.trim() } }),
            _ => Err(cannot()),
        },
    }
}

/// The query of a search, always inside one organization.
pub fn query(module: &Module, org: &str, q: &str, filters: &[Cond]) -> ApiResult<Document> {
    if filters.len() > MAX_FILTERS {
        return Err(ApiError::bad_request(format!(
            "Use at most {MAX_FILTERS} filters."
        )));
    }
    let words = ListQuery {
        q: Some(q.to_owned()),
        ..ListQuery::default()
    };
    let mut all = vec![Records::list_filter(module, org, &words)?];
    for c in filters {
        all.push(condition(module, c)?);
    }
    Ok(doc! { "$and": all })
}

/// One page of logs with how many there are; for payments also what they add up to.
pub async fn search(records: &Records, org: &str, id: &str, s: &Search) -> ApiResult<Value> {
    let module = module(records, id)?;
    let found = query(module, org, &s.q, &s.filters)?;
    let size = if s.page_size == 0 { 25 } else { s.page_size };
    if !(1..=100).contains(&size) {
        return Err(ApiError::bad_request("A page has 1 to 100 rows."));
    }
    let page = s.page.clamp(1, 10_000);
    let order = s.sort.clone().unwrap_or(Order {
        field: "createdAt".into(),
        dir: "desc".into(),
    });
    let path = match order.field.as_str() {
        "createdAt" | "updatedAt" => order.field.clone(),
        key if module.field(key).is_some() => format!("values.{key}"),
        key => return Err(ApiError::bad_request(format!("Cannot sort by {key}."))),
    };
    let dir = if order.dir == "asc" { 1 } else { -1 };
    let at = iso(now_ms());
    let coll = records.coll(id);
    let total = coll.count_documents(found.clone()).await?;
    let rows: Vec<Document> = coll
        .find(found.clone())
        .sort(doc! { path: dir, "_id": dir })
        .skip((page - 1) * size.unsigned_abs())
        .limit(size)
        .await?
        .try_collect()
        .await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|d| RecordView::from_doc(d).json())
        .collect();
    let mut out =
        json!({ "items": items, "total": total, "page": page, "pageSize": size, "at": at });
    if id == PAYMENTS {
        out["totals"] = json!(totals(records, found).await?);
    }
    Ok(out)
}

/// What the payments found add up to, per status.
async fn totals(records: &Records, found: Document) -> ApiResult<Vec<Value>> {
    let rows: Vec<Document> = records
        .coll(PAYMENTS)
        .aggregate([
            doc! { "$match": found },
            doc! { "$group": { "_id": "$values.status", "count": { "$sum": 1 }, "amount": { "$sum": "$values.amount" },
                "fee": { "$sum": "$values.fee" }, "refunded": { "$sum": "$values.refundedAmount" } } },
            doc! { "$sort": { "count": -1, "_id": 1 } },
        ])
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .map(|d| {
            json!({ "status": d.get_str("_id").unwrap_or_default(), "count": number(d, "count"),
                "amount": cents(number(d, "amount")), "fee": cents(number(d, "fee")), "refunded": cents(number(d, "refunded")) })
        })
        .collect())
}

pub fn cents(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// A number of a row, whichever way MongoDB holds it.
#[allow(clippy::cast_precision_loss)]
pub fn number(d: &Document, key: &str) -> f64 {
    match d.get(key) {
        Some(Bson::Double(v)) => *v,
        Some(Bson::Int32(v)) => f64::from(*v),
        Some(Bson::Int64(v)) => *v as f64,
        _ => 0.0,
    }
}

/// Deletes logs for good and says so in the event log. Payments stay: they are the books.
pub async fn wipe(
    records: &Records,
    org: &str,
    id: &str,
    w: &Wipe,
    by: &str,
    why: &str,
) -> ApiResult<u64> {
    let module = module(records, id)?;
    if id == PAYMENTS {
        return Err(ApiError::forbidden("Payment logs cannot be deleted."));
    }
    if id == CAMPAIGNS || id == RECIPIENTS {
        return Err(ApiError::forbidden(
            "Campaign logs follow the campaigns and cannot be deleted.",
        ));
    }
    let gone = if w.ids.is_empty() {
        let before = w.before.as_deref().and_then(instant).ok_or_else(|| {
            ApiError::bad_request(
                "Search first: say what to delete and send the moment of that search as \"before\".",
            )
        })?;
        let mut found = query(module, org, &w.q, &w.filters)?;
        found.insert("createdAt", doc! { "$lte": DateTime::from_millis(before) });
        found
    } else if w.ids.len() > MAX_IDS {
        return Err(ApiError::bad_request(format!(
            "Name at most {MAX_IDS} logs at a time."
        )));
    } else {
        doc! { "orgId": org, "_id": { "$in": &w.ids } }
    };
    let deleted = records.coll(id).delete_many(gone).await?.deleted_count;
    tell_deleted(records, org, module, deleted, by, why).await?;
    Ok(deleted)
}

/// An event for the audit: how many logs went, who did it and why. Nothing when nothing went.
pub async fn tell_deleted(
    records: &Records,
    org: &str,
    module: &Module,
    deleted: u64,
    by: &str,
    why: &str,
) -> ApiResult<()> {
    if deleted == 0 {
        return Ok(());
    }
    let title = format!("{deleted} {} deleted", module.name.to_lowercase());
    let values = json!({ "module": module.id, "count": deleted, "reason": why });
    publish(records, org, "cleanups", &title, values, by).await
}

/// One event of this portal, `logs.<what>.created`.
pub async fn publish(
    records: &Records,
    org: &str,
    what: &str,
    title: &str,
    values: Value,
    by: &str,
) -> ApiResult<()> {
    let data = json!({ "id": portal_engine::seal::token(12), "title": title, "values": values, "changed": [] });
    let ev = Envelope::new(&format!("logs.{what}.created"), "logs", org, by, 0, data);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_looked_for_as_written() {
        assert_eq!(literal("a.b (c)"), "a\\.b \\(c\\)");
        assert_eq!(literal("Zoë"), "Zoë");
    }

    #[test]
    fn days_cover_their_whole_day() {
        assert_eq!(
            iso(moment("2026-12-31", false).unwrap()),
            "2026-12-31T00:00:00Z"
        );
        assert_eq!(
            iso(moment("2026-12-31", true).unwrap()),
            "2026-12-31T23:59:59.999Z"
        );
        assert!(moment("yesterday", false).is_err());
        let d = within(
            "occurredAt",
            None,
            Some(moment("2026-12-31", true).unwrap()),
        );
        let own = d.get_array("$or").unwrap()[0]
            .as_document()
            .unwrap()
            .get_document("values.occurredAt")
            .unwrap();
        assert_eq!(own.get_str("$lt").unwrap(), "2027-01-01T00:00:00");
    }
}
