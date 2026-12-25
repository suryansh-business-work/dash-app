//! Reading the expense ledger: one page of it by every filter people ask for, the names it already knows (so a project
//! or a vendor is picked, not typed a second way), how often each option is used, and deleting an entry.

use crate::dashboard::Entry;
use crate::routes::{every, one, refuse};
use crate::rules::{is_day, number, option_key, text};
use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, Regex, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Which expenses of the ledger.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct LedgerQuery {
    /// Words of the description, vendor, reference, related name or who paid.
    pub q: String,
    /// A category key from Expense settings.
    pub category: String,
    /// A payment method key.
    pub payment_method: String,
    /// Compensation: pending, partial, full or rejected.
    pub status: String,
    /// A related-type key.
    pub related_type: String,
    /// The project, client, event or team, exactly as written.
    pub related_to: String,
    /// Who paid, exactly as written.
    pub paid_by: String,
    /// A cost centre key.
    pub cost_centre: String,
    /// Bills of suppliers: unpaid or paid.
    pub bill: String,
    /// yes for only the expenses without a bill.
    pub missing_bill: String,
    /// First day, `YYYY-MM-DD`.
    pub from: String,
    /// Last day, `YYYY-MM-DD`.
    pub to: String,
    /// date (the default), amount, description, category, vendor or netAmount.
    pub sort: String,
    /// asc or desc (the default).
    pub dir: String,
    /// From 1.
    pub page: u64,
    /// At most 100.
    pub page_size: i64,
    /// The day it is for the reader (the dashboard's months).
    pub today: String,
}

const SORTS: [&str; 6] = [
    "date",
    "amount",
    "description",
    "category",
    "vendor",
    "netAmount",
];

fn filter_of(org: &str, q: &LedgerQuery, days: bool) -> Document {
    let mut f = doc! { "orgId": org, "deletedAt": Bson::Null };
    for (key, value) in [
        ("category", option_key(&q.category)),
        ("paymentMethod", option_key(&q.payment_method)),
        ("relatedType", option_key(&q.related_type)),
        ("costCentre", option_key(&q.cost_centre)),
        ("billStatus", q.bill.trim().to_owned()),
        ("compensationStatus", q.status.trim().to_owned()),
        ("relatedTo", q.related_to.trim().to_owned()),
        ("paidBy", q.paid_by.trim().to_owned()),
    ] {
        if !value.is_empty() {
            f.insert(format!("values.{key}"), value);
        }
    }
    if q.missing_bill == "yes" {
        f.insert("values.attachment", doc! { "$in": [Bson::Null, "", []] });
    }
    let words = q.q.trim();
    if !words.is_empty() {
        let like = Regex {
            pattern: regex::escape(words),
            options: "i".into(),
        };
        let any: Vec<Document> = ["description", "vendor", "reference", "relatedTo", "paidBy"]
            .iter()
            .map(|k| doc! { format!("values.{k}"): like.clone() })
            .collect();
        f.insert("$or", any);
    }
    let mut day = Document::new();
    if days && is_day(&q.from) {
        day.insert("$gte", &q.from);
    }
    if days && is_day(&q.to) {
        day.insert("$lte", &q.to);
    }
    if !day.is_empty() {
        f.insert("values.date", day);
    }
    f
}

/// One page of the ledger, newest spend first, with what all the chosen expenses add up to.
pub async fn page(records: &Records, org: &str, q: &LedgerQuery) -> ApiResult<Value> {
    let coll = records.coll("ledger");
    let filter = filter_of(org, q, true);
    let size = if q.page_size <= 0 {
        25
    } else {
        q.page_size.min(100)
    };
    let sort = if SORTS.contains(&q.sort.as_str()) {
        q.sort.as_str()
    } else {
        "date"
    };
    let dir = if q.dir == "asc" { 1 } else { -1 };
    let page = q.page.clamp(1, 100_000);
    let rows: Vec<Document> = coll
        .find(filter.clone())
        .sort(doc! { format!("values.{sort}"): dir, "_id": dir })
        .skip((page - 1) * size.unsigned_abs())
        .limit(size)
        .await?
        .try_collect()
        .await?;
    // Summed in minor units, so no cent is lost on the way.
    let minor = |k: &str| {
        doc! { "$sum": { "$toLong": { "$round": [{ "$multiply": [{ "$ifNull": [format!("$values.{k}"), 0] }, 100] }, 0] } } }
    };
    let sums: Vec<Document> = coll
        .aggregate(vec![
            doc! { "$match": filter },
            doc! { "$group": {
                "_id": null, "count": { "$sum": 1_i64 }, "amount": minor("amount"), "refunded": minor("refundTotal"),
                "net": minor("netAmount"), "pending": minor("pendingCompensation"),
            } },
        ])
        .await?
        .try_collect()
        .await?;
    let of = |k: &str| {
        sums.first().map_or(0, |d| {
            d.get_i64(k)
                .or_else(|_| d.get_i32(k).map(i64::from))
                .unwrap_or(0)
        })
    };
    let cash = |k: &str| crate::billing::major(of(k));
    let items: Vec<RecordView> = rows.iter().map(RecordView::from_doc).collect();
    Ok(json!({
        "items": items, "total": of("count"), "page": page, "pageSize": size,
        "sums": {
            "amount": cash("amount"), "refunded": cash("refunded"), "net": cash("net"), "pending": cash("pending"),
        },
    }))
}

/// The entries the expense dashboard reads: every filter but the days, which it applies itself.
pub async fn entries(records: &Records, org: &str, q: &LedgerQuery) -> ApiResult<Vec<Entry>> {
    let rows: Vec<Document> = records
        .coll("ledger")
        .find(filter_of(org, q, false))
        .limit(50_000)
        .await?
        .try_collect()
        .await?;
    Ok(rows
        .iter()
        .map(|d| Entry::from_values(&RecordView::from_doc(d).values))
        .collect())
}

/// The most names of one kind the form offers.
const NAMES: usize = 200;

/// The names the ledger already uses: what expenses were for (with their total), vendors and who paid; the most used
/// first.
pub async fn names(records: &Records, org: &str) -> ApiResult<Value> {
    let mut related: BTreeMap<(String, String), (u32, i64)> = BTreeMap::new();
    let mut plain: [BTreeMap<String, u32>; 2] = [BTreeMap::new(), BTreeMap::new()];
    for r in every(records, org, "ledger").await? {
        let v = &r.values;
        if let (Some(kind), Some(name)) = (text(v, "relatedType"), text(v, "relatedTo")) {
            let slot = related.entry((kind, name)).or_default();
            slot.0 += 1;
            slot.1 += crate::billing::minor(number(v, "netAmount"));
        }
        for (i, key) in ["vendor", "paidBy"].iter().enumerate() {
            if let Some(name) = text(v, key) {
                *plain[i].entry(name).or_default() += 1;
            }
        }
    }
    let mut related: Vec<Value> = related
        .into_iter()
        .map(|((kind, name), (count, net))| {
            json!({ "type": kind, "name": name, "count": count, "net": crate::billing::major(net) })
        })
        .collect();
    related.sort_by_key(|r| std::cmp::Reverse(r["count"].as_u64()));
    related.truncate(NAMES);
    let [vendors, people] = plain.map(|all| {
        let mut all: Vec<(String, u32)> = all.into_iter().collect();
        all.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        all.into_iter()
            .take(NAMES)
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    });
    Ok(json!({ "related": related, "vendors": vendors, "people": people }))
}

/// The ledger field an option list fills.
fn field_of(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "category" => "category",
        "payment-method" => "paymentMethod",
        "compensation-method" => "compensationMethod",
        "related-type" => "relatedType",
        "cost-centre" => "costCentre",
        _ => return None,
    })
}

/// How many expenses use one option.
pub async fn used(records: &Records, org: &str, kind: &str, key: &str) -> ApiResult<u64> {
    let Some(field) = field_of(kind) else {
        return Ok(0);
    };
    let filter =
        doc! { "orgId": org, "deletedAt": Bson::Null, format!("values.{field}"): option_key(key) };
    Ok(records.coll("ledger").count_documents(filter).await?)
}

/// Writes on each option of the settings page how many expenses use it.
pub async fn with_usage(records: &Records, org: &str, mut options: Value) -> ApiResult<Value> {
    let mut counts: BTreeMap<(String, String), u32> = BTreeMap::new();
    for r in every(records, org, "ledger").await? {
        for kind in [
            "category",
            "payment-method",
            "compensation-method",
            "related-type",
            "cost-centre",
        ] {
            if let Some(key) = field_of(kind).and_then(|f| text(&r.values, f)) {
                *counts.entry((kind.to_owned(), key)).or_default() += 1;
            }
        }
    }
    for (kind, list) in options.as_object_mut().into_iter().flatten() {
        for o in list.as_array_mut().into_iter().flatten() {
            let key = o["key"].as_str().unwrap_or_default().to_owned();
            let n = counts.get(&(kind.clone(), key)).copied().unwrap_or(0);
            o["used"] = json!(n);
        }
    }
    Ok(options)
}

/// Deletes an entry: an owner or admin any, a member their own while nothing of it was paid back.
pub async fn delete(
    records: &Records,
    org: &str,
    email: &str,
    manager: bool,
    id: &str,
    version: i64,
) -> ApiResult<Value> {
    let r = one(records, org, "ledger", id).await?;
    if !manager {
        if !r.created_by.eq_ignore_ascii_case(email) {
            return Err(ApiError::forbidden(
                "You can delete only the expenses you added. Ask an owner or admin.",
            ));
        }
        if number(&r.values, "compensatedAmount") > 0.0 {
            return Err(refuse(
                "This expense was paid back, so only an owner or admin can delete it.",
            ));
        }
    }
    let gone = records
        .set_deleted(
            org,
            "ledger",
            id,
            true,
            Some(version),
            &Actor::person(email),
        )
        .await?;
    match gone {
        Outcome::Done(_) => Ok(json!({ "deleted": id })),
        Outcome::Conflict(_) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "This expense was changed a moment ago. Reload it and try again.",
        )),
        Outcome::NotFound => Err(ApiError::not_found("That record no longer exists.")),
    }
}
