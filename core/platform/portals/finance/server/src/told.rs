//! Small copies of records other portals hold: the customers and deals of the CRM and the projects of the Client portal
//! an expense can be linked to, and the leads, sign-ups and orders the Startup dashboard counts (without a name). The
//! events of those portals keep them current; a record deleted there leaves only an empty mark here.

use crate::billing::major;
use crate::orders::{keep_newer, sum, word};
use crate::routes::{obj, one_error, save};
use crate::rules::{flag, option_key, text};
use crate::startup::{Metric, Point, months, pct, previous};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, Regex, doc};
use mongodb::{Collection, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::records::Records;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

const TOLD: &str = "_told";
const BY: &str = "finance@events";
/// Records the picker offers at once.
const OFFERED: i64 = 20;

/// The modules listened to: what their records are here, and whether they keep a name for the picker.
const SOURCES: [(&str, &str, bool); 8] = [
    ("crm.contacts", "customer", true),
    ("crm.deals", "deal", true),
    ("client.projects", "project", true),
    ("crm.leads", "lead", false),
    ("customers.customers", "person", false),
    ("ecomm.customers", "shopper", false),
    ("ecomm.orders", "order", false),
    ("dine.orders", "order", false),
];

/// The kind of record a related type of the ledger is about.
fn kind_of(related_type: &str) -> Option<&'static str> {
    match option_key(related_type).as_str() {
        "CLIENT" => Some("customer"),
        "DEAL" => Some("deal"),
        "PROJECT" => Some("project"),
        _ => None,
    }
}

/// The routing keys.
pub fn bindings() -> impl Iterator<Item = String> {
    SOURCES.iter().map(|source| source.0).flat_map(|module| {
        ["created", "updated", "deleted", "restored"].map(|what| format!("{module}.{what}"))
    })
}

fn coll(records: &Records) -> Collection<Document> {
    records.db.collection(TOLD)
}

pub async fn ensure_indexes(records: &Records) -> ApiResult<()> {
    for key in ["day", "name"] {
        let index = IndexModel::builder().keys(doc! { "orgId": 1, "kind": 1, key: 1 });
        coll(records).create_index(index.build()).await?;
    }
    Ok(())
}

/// Keeps what an event says about a record. A record first heard of by a change came before Finance listened, so it
/// can be picked but is not counted as new.
pub async fn take(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some((module, what)) = ev.kind.rsplit_once('.') else {
        return Ok(());
    };
    let Some((_, kind, named)) = SOURCES.iter().find(|(m, ..)| *m == module) else {
        return Ok(());
    };
    let (Some(id), Some(v)) = (ev.data["id"].as_str(), ev.data["values"].as_object()) else {
        return Ok(());
    };
    let org = &ev.org_id;
    let record = format!("{kind}:{id}");
    let key = format!("{org}|{record}");
    let gone = what == "deleted";
    let mut facts = doc! {
        "orgId": org, "kind": kind, "record": &record, "at": &ev.occurred_at, "gone": gone,
        "out": flag(v, "test") == Some(true) || text(v, "status").as_deref() == Some("cancelled"),
    };
    let name = if *named && !gone {
        let title = text(v, "name").or_else(|| ev.data["title"].as_str().map(str::to_owned));
        title.unwrap_or_default().chars().take(200).collect()
    } else {
        String::new()
    };
    let detail = (*named && !gone)
        .then_some(v)
        .and_then(|v| text(v, "company"));
    facts.extend(doc! { "name": &name, "detail": detail.unwrap_or_default() });
    if what == "created" {
        facts.insert("day", ev.occurred_at.get(..10).unwrap_or_default());
    }
    let just_won = *kind == "lead"
        && text(v, "stage").as_deref() == Some("converted")
        && ev.data["changed"]
            .as_array()
            .is_some_and(|c| c.iter().any(|k| k == "stage"));
    if *named || what == "created" || just_won {
        keep_newer(records, TOLD, org, &record, facts).await?;
    } else {
        let newer = doc! { "_id": &key, "at": { "$lte": &ev.occurred_at } };
        coll(records)
            .update_one(newer, doc! { "$set": facts })
            .await?;
    }
    if *kind == "lead" && !gone {
        won(records, &key, ev, text(v, "stage").as_deref()).await?;
    }
    // Told late, an old name renames nothing.
    let newest = doc! { "_id": &key, "at": &ev.occurred_at };
    if !name.is_empty() && coll(records).count_documents(newest).await? > 0 {
        rename(records, org, &record, &name).await?;
    }
    Ok(())
}

/// The day a lead was won: set once, taken away when it is opened again.
async fn won(records: &Records, key: &str, ev: &Envelope, stage: Option<&str>) -> ApiResult<()> {
    let mine = doc! { "_id": key, "at": &ev.occurred_at };
    if stage == Some("converted") {
        let mut first = mine;
        first.insert("wonOn", Bson::Null);
        let day = ev.occurred_at.get(..10).unwrap_or_default();
        coll(records)
            .update_one(first, doc! { "$set": { "wonOn": day } })
            .await?;
    } else {
        coll(records)
            .update_one(mine, doc! { "$unset": { "wonOn": "" } })
            .await?;
    }
    Ok(())
}

/// Expenses linked to a record go by the name it has now.
async fn rename(records: &Records, org: &str, record: &str, name: &str) -> ApiResult<()> {
    let linked = obj(json!({ "relatedRecord": record }));
    for r in records.all(org, "ledger", &linked).await? {
        if text(&r.values, "relatedTo").as_deref() != Some(name) {
            let set = obj(json!({ "relatedTo": name }));
            save(records, org, "ledger", &r, set, BY).await?;
        }
    }
    Ok(())
}

/// Ties an expense to the record it names (`record`), under the name the record has. One that is linked already stays
/// so when its record is deleted since (`was`).
pub async fn link(
    records: &Records,
    org: &str,
    values: &mut Map<String, Value>,
    record: &str,
    was: Option<&str>,
) -> ApiResult<()> {
    let record = record.trim();
    values.insert("relatedRecord".into(), Value::Null);
    let kind = text(values, "relatedType").and_then(|t| kind_of(&t));
    if record.is_empty() || kind.is_none() {
        return Ok(());
    }
    let mine = doc! { "_id": format!("{org}|{record}"), "orgId": org, "kind": kind, "gone": false };
    if let Some(d) = coll(records).find_one(mine).await? {
        values.insert("relatedTo".into(), json!(word(&d, "name")));
    } else if was != Some(record) {
        return Err(one_error(
            "relatedTo",
            "This record is no longer there. Pick another, or type a name.",
        ));
    }
    values.insert("relatedRecord".into(), json!(record));
    Ok(())
}

/// Which records the ledger's form offers.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct RecordQuery {
    /// The related type: CLIENT (customers of the CRM), DEAL (its deals) or PROJECT (projects of the Client portal).
    pub related_type: String,
    /// Part of the name or the company.
    pub q: String,
    /// Only this one, like `deal:0192…`.
    pub record: String,
}

/// Up to 20 records to link an expense to, each with the expenses it has so far.
pub async fn offered(records: &Records, org: &str, q: &RecordQuery) -> ApiResult<Value> {
    let mut mine = doc! { "orgId": org, "gone": false, "name": { "$gt": "" } };
    if !q.record.is_empty() {
        mine.insert("record", &q.record);
    } else if let Some(kind) = kind_of(&q.related_type) {
        mine.insert("kind", kind);
    } else {
        return Ok(json!({ "records": [] }));
    }
    let words = q.q.trim();
    if !words.is_empty() {
        let like = Regex {
            pattern: regex::escape(words),
            options: "i".into(),
        };
        mine.insert(
            "$or",
            vec![doc! { "name": &like }, doc! { "detail": &like }],
        );
    }
    let found: Vec<Document> = coll(records)
        .find(mine)
        .sort(doc! { "name": 1, "_id": 1 })
        .limit(OFFERED)
        .await?
        .try_collect()
        .await?;
    let ids: Vec<&str> = found.iter().map(|d| word(d, "record")).collect();
    let cents = doc! { "$toLong": { "$round": [{ "$multiply": [{ "$ifNull": ["$values.netAmount", 0] }, 100] }, 0] } };
    let spent: Vec<Document> = records
        .coll("ledger")
        .aggregate(vec![
            doc! { "$match": { "orgId": org, "deletedAt": Bson::Null, "values.relatedRecord": { "$in": &ids } } },
            doc! { "$group": { "_id": "$values.relatedRecord", "count": { "$sum": 1_i64 }, "net": { "$sum": cents } } },
        ])
        .await?
        .try_collect()
        .await?;
    let spent: HashMap<&str, &Document> = spent.iter().map(|d| (word(d, "_id"), d)).collect();
    let rows: Vec<Value> = found
        .iter()
        .map(|d| {
            let of = |k: &str| spent.get(word(d, "record")).map_or(0, |s| sum(s, k));
            json!({
                "record": word(d, "record"), "name": word(d, "name"), "detail": word(d, "detail"),
                "count": of("count"), "net": major(of("net")),
            })
        })
        .collect();
    Ok(json!({ "records": rows }))
}

/// The figures counted from other portals: key, name, kinds of record (the first that has any), the day counted by,
/// what it tells and how it is worked out.
type Counted = (
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static str,
    &'static str,
    &'static str,
);
pub const COUNTED: [Counted; 4] = [
    (
        "new_leads",
        "New leads",
        &["lead"],
        "day",
        "Leads that came into the CRM in the period.",
        "Leads added to the CRM",
    ),
    (
        "leads_won",
        "Leads won",
        &["lead"],
        "wonOn",
        "Leads that became customers in the period.",
        "Leads the CRM moved to converted",
    ),
    (
        "new_sign_ups",
        "New sign-ups",
        &["person", "shopper"],
        "day",
        "People who became known as a customer in the period.",
        "New people of the Customers portal, or of the shop without it",
    ),
    (
        "orders",
        "Orders",
        &["order"],
        "day",
        "Orders taken in the period, cancelled ones left out.",
        "Orders of the shop and of Dine",
    ),
];

/// Every counted figure of a period that has something to count, with the day counting began. `by_hand` names the
/// figures a person entered for the period: those win.
pub async fn figures(
    records: &Records,
    org: &str,
    from: &str,
    to: &str,
    by_hand: &[String],
) -> ApiResult<Vec<Value>> {
    let mut out = Vec::new();
    for (key, label, kinds, field, ..) in COUNTED {
        if by_hand.iter().any(|k| k == key) {
            continue;
        }
        for kind in kinds {
            let Some((metric, since)) = count(records, org, (kind, field), from, to).await? else {
                continue;
            };
            out.push(json!({ "key": key, "label": label, "metric": metric, "since": since }));
            break;
        }
    }
    Ok(out)
}

#[allow(clippy::cast_precision_loss)]
async fn count(
    records: &Records,
    org: &str,
    (kind, field): (&str, &str),
    from: &str,
    to: &str,
) -> ApiResult<Option<(Metric, String)>> {
    let first: Vec<Document> = coll(records)
        .aggregate(vec![
            doc! { "$match": { "orgId": org, "kind": kind } },
            doc! { "$group": { "_id": null, "since": { "$min": { "$min": ["$day", "$wonOn"] } } } },
        ])
        .await?
        .try_collect()
        .await?;
    let Some(since) = first.first().and_then(|d| d.get_str("since").ok()) else {
        return Ok(None);
    };
    let (before, until) = previous(from, to);
    let days: Vec<Document> = coll(records)
        .aggregate(vec![
            doc! { "$match": { "orgId": org, "kind": kind, "gone": false, "out": false, field: { "$gte": &before, "$lte": to } } },
            doc! { "$group": { "_id": format!("${field}"), "count": { "$sum": 1_i64 } } },
        ])
        .await?
        .try_collect()
        .await?;
    let total = |fits: &dyn Fn(&str) -> bool| -> f64 {
        let fitting = days.iter().filter(|d| fits(word(d, "_id")));
        fitting.map(|d| sum(d, "count") as f64).sum()
    };
    let now = total(&|day| day >= from);
    let then = total(&|day| day <= until.as_str());
    let series = months(from, to)
        .into_iter()
        .map(|(month, label)| Point {
            label,
            value: total(&|day| day >= from && day.starts_with(&month)),
        })
        .collect();
    // Before Finance listened there was nothing to count, so a period that began then compares with nothing.
    let delta_pct = (since <= before.as_str()).then(|| crate::money::round2(pct(now, then)));
    let metric = Metric {
        value: now,
        delta_pct,
        series,
    };
    Ok(Some((metric, since.to_owned())))
}
