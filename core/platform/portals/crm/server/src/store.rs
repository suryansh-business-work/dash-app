//! What the CRM keeps beside its records: per-organization settings (lead stages, custom fields, email settings),
//! quality score models with their versions, each lead's quality evidence and its stage history.

use crate::quality::{self, Config};
use crate::rules::CustomField;
use crate::stages::{self, Pipeline, Pipelines};
use futures::TryStreamExt;
use mongodb::bson::{self, Bson, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde_json::{Map, Value};

pub const SETTINGS: &str = "crm_settings";
pub const QUALITY: &str = "crm_quality";
pub const EVIDENCE: &str = "crm_evidence";
pub const HISTORY: &str = "crm_stage_history";
/// Which leads were placed on the map, and from what (`places::place_key`): a lead is placed again only when its map
/// link, city or area changed, or the location list did.
pub const GEO_CHECKED: &str = "crm_geo_checked";

pub fn coll(db: &Database, name: &str) -> Collection<Document> {
    db.collection::<Document>(name)
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    coll(db, HISTORY)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "lead": 1, "at": 1 })
                .build(),
        )
        .await?;
    coll(db, QUALITY)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "org": 1, "leadType": 1, "version": 1 })
                .options(IndexOptions::builder().unique(true).build())
                .build(),
        )
        .await?;
    crate::leads::notes::ensure_indexes(db).await?;
    crate::leads::comms::ensure_indexes(db).await?;
    crate::leads::conversations::ensure_indexes(db).await?;
    crate::leads::website::ensure_indexes(db).await?;
    crate::leads::ai::ensure_indexes(db).await?;
    crate::leads::cold::ensure_indexes(db).await?;
    crate::leads::social::ensure_indexes(db).await?;
    crate::leads::chats::ensure_indexes(db).await?;
    crate::leads::campaigns::ensure_indexes(db).await?;
    crate::leads::visits::ensure_indexes(db).await?;
    crate::leads::whatsapp::ensure_indexes(db).await?;
    crate::leads::surveys::ensure_indexes(db).await?;
    crate::leads::open_surveys::ensure_indexes(db).await?;
    crate::leads::activity::ensure_indexes(db).await?;
    Ok(())
}

pub fn now_ms() -> i64 {
    bson::DateTime::now().timestamp_millis()
}

pub fn now_iso() -> String {
    bson::DateTime::now()
        .try_to_rfc3339_string()
        .unwrap_or_default()
}

/// Milliseconds of an RFC 3339 time, 0 when it is not one.
pub fn ms_of(iso: &str) -> i64 {
    bson::DateTime::parse_rfc3339_str(iso).map_or(0, |d| d.timestamp_millis())
}

pub fn to_bson(v: &Value) -> ApiResult<Bson> {
    bson::to_bson(v).map_err(|e| ApiError::internal(&e))
}

pub fn to_json(b: Option<&Bson>) -> Value {
    b.cloned().map_or(Value::Null, Bson::into_relaxed_extjson)
}

fn int(d: &Document, k: &str) -> i64 {
    match d.get(k) {
        Some(Bson::Int64(n)) => *n,
        Some(Bson::Int32(n)) => i64::from(*n),
        _ => 0,
    }
}

/// A settings document: its data (None when never saved) and revision (0 when never saved).
pub async fn setting(db: &Database, org: &str, kind: &str) -> ApiResult<(Option<Value>, i64)> {
    let d = coll(db, SETTINGS)
        .find_one(doc! { "_id": format!("{org}:{kind}") })
        .await?;
    Ok(d.map_or((None, 0), |d| {
        (Some(to_json(d.get("data"))), int(&d, "revision"))
    }))
}

/// Saves settings when `revision` is still the stored one; a stale one is refused so nobody's work is lost.
pub async fn save_setting(
    db: &Database,
    org: &str,
    kind: &str,
    data: &Value,
    revision: i64,
    by: &str,
) -> ApiResult<i64> {
    let id = format!("{org}:{kind}");
    let set = doc! { "org": org, "kind": kind, "data": to_bson(data)?, "revision": revision + 1, "updatedBy": by, "updatedAt": bson::DateTime::now() };
    let stale = || {
        ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "Someone else saved these settings a moment ago. Reload them and try again.",
        )
    };
    if revision == 0 {
        coll(db, SETTINGS).insert_one(doc! { "_id": &id, "org": org, "kind": kind, "data": to_bson(data)?, "revision": 1_i64, "updatedBy": by, "updatedAt": bson::DateTime::now() }).await.map_err(|_| stale())?;
        return Ok(1);
    }
    let res = coll(db, SETTINGS)
        .update_one(
            doc! { "_id": &id, "revision": revision },
            doc! { "$set": set },
        )
        .await?;
    if res.matched_count == 0 {
        return Err(stale());
    }
    Ok(revision + 1)
}

/// The organization's location list and its revision. Until an admin saves theirs, one that works in rupees starts
/// with the main Indian cities and any other with an empty list.
pub async fn locations_of(
    records: &Records,
    org: &str,
) -> ApiResult<(Vec<crate::leads::places::Location>, i64)> {
    let (data, revision) = setting(&records.db, org, "locations").await?;
    let list = data.and_then(|d| serde_json::from_value(d).ok());
    Ok((
        list.unwrap_or_else(|| {
            if records.currency(org) == "INR" {
                crate::leads::places::defaults()
            } else {
                Vec::new()
            }
        }),
        revision,
    ))
}

/// The settings kind a pipeline is kept under: the shared one, or a lead type's own.
pub fn stages_kind(lead_type: Option<&str>) -> String {
    lead_type.map_or_else(|| "stages".to_owned(), |t| format!("stages:{t}"))
}

/// The organization's pipelines: the shared one (the default until an admin saves theirs) and the lead types' own.
pub async fn pipelines_of(db: &Database, org: &str) -> ApiResult<Pipelines> {
    let prefix = format!("{org}:stages");
    let docs: Vec<Document> = coll(db, SETTINGS)
        .find(doc! { "_id": { "$gte": &prefix, "$lt": format!("{org}:staget") } })
        .await?
        .try_collect()
        .await?;
    let mut out = Pipelines {
        shared: Pipeline {
            stages: stages::defaults(),
            revision: 0,
        },
        own: std::collections::BTreeMap::new(),
    };
    for d in docs {
        let Some(list) = stages::from_value(&to_json(d.get("data"))) else {
            continue;
        };
        let p = Pipeline {
            stages: list,
            revision: int(&d, "revision"),
        };
        let kind = d.get_str("kind").unwrap_or_default();
        if kind == "stages" {
            out.shared = p;
        } else if let Some(t) = kind.strip_prefix("stages:") {
            out.own.insert(t.to_owned(), p);
        }
    }
    Ok(out)
}

pub async fn fields_of(db: &Database, org: &str) -> ApiResult<(Vec<CustomField>, i64)> {
    let (data, revision) = setting(db, org, "fields").await?;
    Ok((
        data.and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default(),
        revision,
    ))
}

// ---- Quality models ----

pub fn model_view(d: &Document) -> Value {
    let mut out = Map::new();
    for k in [
        "leadType",
        "status",
        "changeNote",
        "createdBy",
        "updatedBy",
        "publishedBy",
    ] {
        out.insert(k.into(), to_json(d.get(k)));
    }
    for k in ["version", "revision"] {
        out.insert(k.into(), Value::from(int(d, k)));
    }
    for k in ["createdAt", "updatedAt", "publishedAt"] {
        let v = match d.get(k) {
            Some(Bson::DateTime(t)) => t.try_to_rfc3339_string().map_or(Value::Null, Value::String),
            _ => Value::Null,
        };
        out.insert(k.into(), v);
    }
    out.insert("id".into(), to_json(d.get("_id")));
    out.insert("config".into(), to_json(d.get("config")));
    Value::Object(out)
}

pub fn config_of(d: &Document) -> Config {
    serde_json::from_value(to_json(d.get("config"))).unwrap_or_else(|_| quality::default_config())
}

async fn latest(
    db: &Database,
    org: &str,
    lead_type: &str,
    status: &str,
) -> ApiResult<Option<Document>> {
    Ok(coll(db, QUALITY)
        .find_one(doc! { "org": org, "leadType": lead_type, "status": status })
        .sort(doc! { "version": -1 })
        .await?)
}

/// The published model every score of `lead_type` is worked out with; version 1 (the default) is made the first
/// time it is asked for. A racing seed is harmless (the unique index keeps one).
pub async fn published(db: &Database, org: &str, lead_type: &str) -> ApiResult<Document> {
    if let Some(d) = latest(db, org, lead_type, "published").await? {
        return Ok(d);
    }
    let exists = coll(db, QUALITY)
        .find_one(doc! { "org": org, "leadType": lead_type })
        .await?
        .is_some();
    if !exists {
        let config =
            serde_json::to_value(quality::default_config()).map_err(|e| ApiError::internal(&e))?;
        let now = bson::DateTime::now();
        let _ = coll(db, QUALITY)
            .insert_one(doc! {
                "_id": uuid::Uuid::new_v4().simple().to_string(), "org": org, "leadType": lead_type, "version": 1_i64,
                "status": "published", "config": to_bson(&config)?, "changeNote": "Default scoring model", "revision": 0_i64,
                "createdBy": "system", "updatedBy": "system", "publishedBy": "system", "publishedAt": now, "createdAt": now, "updatedAt": now,
            })
            .await;
    }
    latest(db, org, lead_type, "published")
        .await?
        .ok_or_else(|| ApiError::not_found("No published scoring model for this lead type."))
}

pub async fn versions(db: &Database, org: &str, lead_type: &str) -> ApiResult<Vec<Document>> {
    Ok(coll(db, QUALITY)
        .find(doc! { "org": org, "leadType": lead_type })
        .sort(doc! { "version": -1 })
        .limit(100)
        .await?
        .try_collect()
        .await?)
}

pub async fn next_version(db: &Database, org: &str, lead_type: &str) -> ApiResult<i64> {
    let top = coll(db, QUALITY)
        .find_one(doc! { "org": org, "leadType": lead_type })
        .sort(doc! { "version": -1 })
        .await?;
    Ok(top.map_or(0, |d| int(&d, "version")) + 1)
}

// ---- Evidence ----

pub async fn evidence_all(
    db: &Database,
    org: &str,
) -> ApiResult<Vec<(String, Map<String, Value>, Value)>> {
    let docs: Vec<Document> = coll(db, EVIDENCE)
        .find(doc! { "org": org })
        .await?
        .try_collect()
        .await?;
    Ok(docs
        .iter()
        .map(|d| {
            (
                d.get_str("lead").unwrap_or_default().to_owned(),
                to_json(d.get("items"))
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
                to_json(d.get("result")),
            )
        })
        .collect())
}

// ---- Stage history ----

pub async fn add_history(
    db: &Database,
    org: &str,
    lead: &str,
    from: &str,
    to: &str,
    by: &str,
) -> ApiResult<()> {
    coll(db, HISTORY)
        .insert_one(
            doc! { "org": org, "lead": lead, "from": from, "to": to, "at": now_ms(), "by": by },
        )
        .await?;
    Ok(())
}

pub async fn history(
    db: &Database,
    org: &str,
    lead: Option<&str>,
) -> ApiResult<Vec<stages::Transition>> {
    let mut filter = doc! { "org": org };
    if let Some(l) = lead {
        filter.insert("lead", l);
    }
    let docs: Vec<Document> = coll(db, HISTORY)
        .find(filter)
        .sort(doc! { "at": 1 })
        .limit(50_000)
        .await?
        .try_collect()
        .await?;
    Ok(docs
        .iter()
        .map(|d| stages::Transition {
            lead: d.get_str("lead").unwrap_or_default().to_owned(),
            from: d.get_str("from").unwrap_or_default().to_owned(),
            to: d.get_str("to").unwrap_or_default().to_owned(),
            at: int(d, "at"),
        })
        .collect())
}

pub async fn history_by(db: &Database, org: &str, lead: &str) -> ApiResult<Vec<Value>> {
    let docs: Vec<Document> = coll(db, HISTORY)
        .find(doc! { "org": org, "lead": lead })
        .sort(doc! { "at": -1 })
        .limit(100)
        .await?
        .try_collect()
        .await?;
    Ok(docs
        .iter()
        .map(|d| {
            let at = bson::DateTime::from_millis(int(d, "at")).try_to_rfc3339_string().unwrap_or_default();
            serde_json::json!({ "from": d.get_str("from").unwrap_or_default(), "to": d.get_str("to").unwrap_or_default(), "at": at, "by": d.get_str("by").unwrap_or_default(), "why": d.get_str("why").unwrap_or_default() })
        })
        .collect())
}
