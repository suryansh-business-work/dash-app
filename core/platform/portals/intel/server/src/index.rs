//! Intel's own search index, in its own database, filled from the record events of the other portals.
//!
//! `_docs` holds one document per record (`org|portal|module|record`): its readable fields as text and who may see
//! it. `_passages` holds the same text cut into searchable pieces. `_sources` remembers when each module last sent
//! something. A deleted record stays as an empty marker for a month, so that a late event cannot bring it back.

use crate::known::{
    FILE_POLICY, FILES, INTEL, Kind, Known, NOTE_POLICY, NOTES, OUTSIDE, OUTSIDE_POLICY, known,
};
use crate::rules;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Database, IndexModel};
use portal_engine::def::{DEFAULT_CURRENCY, FieldType};
use portal_engine::definitions::FieldInfo;
use portal_engine::events::Envelope;
use portal_engine::jobs::{JobCtx, JobKind, Step};
use portal_engine::money::money;
use portal_engine::records::Records;
use serde_json::{Map, Value, json};

pub const DOCS: &str = "_docs";
pub const PASSAGES: &str = "_passages";
pub const SOURCES: &str = "_sources";
pub const REBUILD: &str = "reindex";

/// How long the marker of a deleted record stays.
const MARKER_DAYS: i64 = 30;
/// How many records one step of a rebuild writes.
const BATCH: i64 = 100;
const DAY_MS: i64 = 86_400_000;

type Db<T> = Result<T, mongodb::error::Error>;

fn is_duplicate(e: &mongodb::error::Error) -> bool {
    e.to_string().contains("E11000")
}

pub fn docs(db: &Database) -> Collection<Document> {
    db.collection(DOCS)
}

pub fn passages(db: &Database) -> Collection<Document> {
    db.collection(PASSAGES)
}

pub async fn ensure_indexes(db: &Database) -> Db<()> {
    let plain = |keys: Document| IndexModel::builder().keys(keys).build();
    docs(db)
        .create_indexes([
            plain(doc! { "org": 1, "words": 1 }),
            plain(doc! { "org": 1, "portal": 1, "module": 1, "eventAt": -1 }),
            plain(doc! { "deleted": 1, "eventAt": 1 }),
        ])
        .await?;
    passages(db)
        .create_indexes([
            plain(doc! { "doc": 1 }),
            IndexModel::builder()
                .keys(doc! { "org": 1, "title": "text", "where": "text", "text": "text" })
                .options(
                    IndexOptions::builder()
                        .name("search".to_owned())
                        .weights(doc! { "title": 6, "where": 2, "text": 1 })
                        .default_language("english".to_owned())
                        .language_override("searchLanguage".to_owned())
                        .build(),
                )
                .build(),
        ])
        .await?;
    Ok(())
}

pub fn doc_id(org: &str, portal: &str, module: &str, record: &str) -> String {
    format!("{org}|{portal}|{module}|{record}")
}

/// One record, ready for the index.
#[derive(Debug, Clone, Default)]
pub struct Entry {
    pub org: String,
    pub portal: String,
    pub module: String,
    pub record: String,
    pub title: String,
    /// "CRM Deals Deal": also searchable.
    pub where_text: String,
    /// Whose record it is, in a module with an owner; "" when the record names nobody (then only managers see it).
    pub owner: Option<String>,
    /// The only person who may see it, managers included (a private note).
    pub only: Option<String>,
    pub admins_only: bool,
    pub policy: String,
    /// `(key, label, text)`.
    pub fields: Vec<(String, String, String)>,
    /// When the event happened, in milliseconds.
    pub at: i64,
}

fn text_or_null(v: Option<&str>) -> Bson {
    v.map_or(Bson::Null, |s| Bson::String(s.to_lowercase()))
}

/// Writes a document unless a newer event already did. False: it was older.
async fn write_doc(db: &Database, id: &str, at: i64, set: Document) -> Db<bool> {
    let res = docs(db)
        .update_one(
            doc! { "_id": id, "eventAt": { "$lte": at } },
            doc! { "$set": set },
        )
        .upsert(true)
        .await;
    match res {
        Ok(_) => Ok(true),
        Err(e) if is_duplicate(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Puts a record in the index, or replaces what was there.
pub async fn put(db: &Database, e: &Entry) -> Db<()> {
    let id = doc_id(&e.org, &e.portal, &e.module, &e.record);
    let text = e
        .fields
        .iter()
        .map(|(_, label, text)| format!("{label}: {text}"))
        .collect::<Vec<_>>()
        .join("\n");
    let flagged = rules::gives_orders(&e.title) || rules::gives_orders(&text);
    let fields: Vec<Document> = e
        .fields
        .iter()
        .map(|(key, label, text)| doc! { "key": key, "label": label, "text": text })
        .collect();
    let mut words = rules::all_words(&e.title);
    words.truncate(12);
    let written = write_doc(
        db,
        &id,
        e.at,
        doc! {
            "org": &e.org, "portal": &e.portal, "module": &e.module, "record": &e.record,
            "title": &e.title, "words": words, "where": &e.where_text,
            "owner": text_or_null(e.owner.as_deref()), "only": text_or_null(e.only.as_deref()),
            "adminsOnly": e.admins_only, "policy": &e.policy, "flagged": flagged, "deleted": false,
            "fields": fields, "eventAt": e.at, "indexedAt": DateTime::now(),
        },
    )
    .await?;
    if !written {
        return Ok(());
    }
    let mut pieces = rules::passages(&text);
    if pieces.is_empty() {
        pieces.push(String::new()); // the title alone is searchable
    }
    let rows: Vec<Document> = pieces
        .iter()
        .enumerate()
        .map(|(n, text)| {
            doc! {
                "_id": format!("{id}|{}|{n}", e.at), "doc": &id, "org": &e.org, "portal": &e.portal,
                "title": &e.title, "where": &e.where_text, "text": text, "policy": &e.policy, "eventAt": e.at,
                "owner": text_or_null(e.owner.as_deref()), "only": text_or_null(e.only.as_deref()),
                "adminsOnly": e.admins_only,
            }
        })
        .collect();
    let coll = passages(db);
    coll.delete_many(doc! { "doc": &id, "eventAt": { "$lte": e.at } })
        .await?;
    match coll.insert_many(rows).await {
        Err(err) if !is_duplicate(&err) => Err(err),
        _ => Ok(()),
    }
}

/// Takes a record out: its text is gone at once, an empty marker stays.
pub async fn remove(
    db: &Database,
    org: &str,
    portal: &str,
    module: &str,
    record: &str,
    at: i64,
) -> Db<()> {
    let id = doc_id(org, portal, module, record);
    let set = doc! {
        "org": org, "portal": portal, "module": module, "record": record, "title": "", "words": [], "where": "",
        "owner": "", "only": Bson::Null, "adminsOnly": true, "policy": "", "flagged": false, "deleted": true,
        "fields": [], "eventAt": at, "indexedAt": DateTime::now(),
    };
    if write_doc(db, &id, at, set).await? {
        passages(db)
            .delete_many(doc! { "doc": &id, "eventAt": { "$lte": at } })
            .await?;
    }
    Ok(())
}

/// A field's value as a person reads it; `None` when there is nothing to keep.
async fn field_text(
    records: &Records,
    org: &str,
    kind: &Kind,
    f: &FieldInfo,
    v: &Value,
) -> Db<Option<String>> {
    let text = match (f.kind, v) {
        (_, Value::Null) => return Ok(None),
        (FieldType::Select, Value::String(s)) => f.option_label(s).to_owned(),
        (FieldType::Multiselect | FieldType::Tags, Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(|s| f.option_label(s))
            .collect::<Vec<_>>()
            .join(", "),
        (FieldType::Boolean, Value::Bool(b)) => if *b { "Yes" } else { "No" }.to_owned(),
        (FieldType::Currency, Value::Number(n)) => {
            let code = match f.currency.as_deref() {
                Some(c) if c != DEFAULT_CURRENCY => c.to_owned(),
                _ => records.currency(org),
            };
            money(n.as_f64().unwrap_or_default(), &code)
        }
        (FieldType::Datetime, Value::String(s)) => s
            .get(..16)
            .map_or_else(|| s.clone(), |t| format!("{} UTC", t.replace('T', " "))),
        (FieldType::Ref, Value::String(record)) => {
            match linked_title(records, org, kind, f, record).await? {
                Some(title) => title,
                None => return Ok(None),
            }
        }
        (FieldType::File, v) => {
            let one = std::slice::from_ref(v);
            v.as_array()
                .map_or(one, Vec::as_slice)
                .iter()
                .filter_map(|x| x["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
        (_, Value::String(s)) if rules::is_structure(s) => return Ok(None),
        (_, Value::String(s)) => rules::plain(s),
        (_, Value::Number(n)) => n.to_string(),
        _ => return Ok(None),
    };
    let text = rules::scrub(text.trim());
    Ok((!text.is_empty()).then_some(text))
}

/// The title of the record a field links to, when Intel has it and anyone with the portal may see it.
async fn linked_title(
    records: &Records,
    org: &str,
    kind: &Kind,
    f: &FieldInfo,
    record: &str,
) -> Db<Option<String>> {
    let known = known(records);
    let Some(target) = f
        .module
        .as_deref()
        .and_then(|m| known.kind(&kind.portal, m))
        .filter(|k| k.owner.is_none())
    else {
        return Ok(None);
    };
    let id = doc_id(org, &target.portal, &target.module, record);
    let row = docs(&records.db)
        .find_one(doc! { "_id": id, "deleted": false, "policy": &target.policy })
        .projection(doc! { "title": 1 })
        .await?;
    Ok(row.and_then(|d| d.get_str("title").ok().map(str::to_owned)))
}

async fn entry_of(
    records: &Records,
    kind: &Kind,
    org: &str,
    record: &str,
    values: &Map<String, Value>,
    at: i64,
) -> Db<Entry> {
    let mut fields = Vec::new();
    let mut title = String::new();
    for f in &kind.fields {
        let Some(text) = field_text(
            records,
            org,
            kind,
            f,
            values.get(&f.key).unwrap_or(&Value::Null),
        )
        .await?
        else {
            continue;
        };
        if f.key == kind.title_field {
            title = rules::title_of(&text, 200);
        }
        fields.push((f.key.clone(), f.label.clone(), text));
    }
    if title.is_empty() {
        title = format!("{} without a name", kind.singular);
    }
    Ok(Entry {
        org: org.to_owned(),
        portal: kind.portal.clone(),
        module: kind.module.clone(),
        record: record.to_owned(),
        title,
        where_text: kind.where_text(),
        owner: kind.owner.as_ref().map(|key| {
            values
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned()
        }),
        only: None,
        admins_only: false,
        policy: kind.policy.clone(),
        fields,
        at,
    })
}

/// The moment of an event in milliseconds; now when it does not say.
fn moment(ev: &Envelope) -> i64 {
    DateTime::parse_rfc3339_str(&ev.occurred_at)
        .unwrap_or_else(|_| DateTime::now())
        .timestamp_millis()
}

/// A record changed while its portal's definition is missing: what the index had of it is no longer right and goes.
async fn outdate(
    db: &Database,
    org: &str,
    portal: &str,
    module: &str,
    record: &str,
    at: i64,
) -> Db<()> {
    let had = doc! { "_id": doc_id(org, portal, module, record), "deleted": false };
    if docs(db).find_one(had).await?.is_some() {
        remove(db, org, portal, module, record, at).await?;
    }
    Ok(())
}

/// What an event from another portal does to the index. Every event that is not a record Intel may keep is ignored.
/// `snapshot` is a portal sending a record again because `platform.snapshot.requested` asked for it.
pub async fn on_event(records: &Records, ev: &Envelope) -> Result<(), String> {
    let mut parts = ev.kind.split('.');
    let (Some(portal), Some(module), Some(verb), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Ok(());
    };
    if portal != ev.source || ev.org_id.is_empty() {
        return Ok(());
    }
    let Some(record) = ev.data["id"].as_str().filter(|r| !r.is_empty()) else {
        return Ok(());
    };
    let fail = |e: mongodb::error::Error| e.to_string();
    let at = moment(ev);
    let known = known(records);
    let Some(kind) = known.kind(portal, module) else {
        if known.unheard(portal) {
            outdate(&records.db, &ev.org_id, portal, module, record, at)
                .await
                .map_err(fail)?;
        }
        return Ok(());
    };
    match verb {
        "created" | "updated" | "restored" | "snapshot" => {
            let Some(values) = ev.data["values"].as_object() else {
                return Ok(());
            };
            let entry = entry_of(records, kind, &ev.org_id, record, values, at)
                .await
                .map_err(fail)?;
            put(&records.db, &entry).await.map_err(fail)?;
        }
        "deleted" => remove(&records.db, &ev.org_id, portal, module, record, at)
            .await
            .map_err(fail)?,
        _ => return Ok(()),
    }
    let mut seen = doc! { "lastEventAt": at };
    if verb == "snapshot" {
        seen.insert("lastSnapshotAt", DateTime::now().timestamp_millis());
    }
    records
        .db
        .collection::<Document>(SOURCES)
        .update_one(
            doc! { "_id": format!("{}|{portal}|{module}", ev.org_id) },
            doc! {
                "$set": { "org": &ev.org_id, "portal": portal, "module": module },
                "$max": seen,
            },
        )
        .upsert(true)
        .await
        .map_err(fail)?;
    Ok(())
}

/// Everything Intel keeps of an organization that no longer exists.
pub async fn forget_org(db: &Database, org: &str) -> Db<()> {
    for coll in [
        DOCS,
        PASSAGES,
        SOURCES,
        crate::chats::CHATS,
        crate::chats::MESSAGES,
        crate::notes::STORE,
        crate::audit::AUDIT,
        crate::suggestions::STORE,
    ] {
        db.collection::<Document>(coll)
            .delete_many(doc! { "org": org })
            .await?;
    }
    for coll in [crate::settings::SETTINGS, crate::settings::STATE] {
        db.collection::<Document>(coll)
            .delete_one(doc! { "_id": org })
            .await?;
    }
    Ok(())
}

/// A text of a stored document; empty without one.
pub fn text<'a>(d: &'a Document, key: &str) -> &'a str {
    d.get_str(key).unwrap_or_default()
}

/// Now, in milliseconds.
pub fn now() -> i64 {
    DateTime::now().timestamp_millis()
}

/// A stored document written again by today's rules: fields that became private go, text is checked again. `None`:
/// the module is no longer read at all.
fn renewed(known: &Known, d: &Document) -> Option<Entry> {
    let stored: Vec<(String, String, String)> = d
        .get_array("fields")
        .map(|a| {
            a.iter()
                .filter_map(Bson::as_document)
                .map(|f| {
                    (
                        text(f, "key").to_owned(),
                        text(f, "label").to_owned(),
                        rules::scrub(text(f, "text")),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let mut e = Entry {
        org: text(d, "org").to_owned(),
        portal: text(d, "portal").to_owned(),
        module: text(d, "module").to_owned(),
        record: text(d, "record").to_owned(),
        title: rules::scrub(text(d, "title")),
        where_text: text(d, "where").to_owned(),
        owner: d.get_str("owner").ok().map(str::to_owned),
        only: d.get_str("only").ok().map(str::to_owned),
        admins_only: d.get_bool("adminsOnly").unwrap_or(true),
        policy: NOTE_POLICY.to_owned(),
        fields: stored,
        at: d.get_i64("eventAt").unwrap_or_default(),
    };
    if e.portal == INTEL && e.module == FILES {
        FILE_POLICY.clone_into(&mut e.policy);
        return Some(e);
    }
    if e.portal == INTEL && e.module == NOTES {
        return Some(e);
    }
    if e.portal == OUTSIDE {
        OUTSIDE_POLICY.clone_into(&mut e.policy);
        return Some(e);
    }
    let kind = known.kind(&e.portal, &e.module)?;
    e.owner = kind.owner.as_ref().map(|key| {
        let named = e.fields.iter().find(|(k, _, _)| k == key);
        e.owner
            .clone()
            .or_else(|| named.map(|(_, _, t)| t.clone()))
            .unwrap_or_default()
    });
    e.fields
        .retain(|(key, _, _)| kind.fields.iter().any(|f| f.key == *key));
    if kind.fields.iter().all(|f| f.key != kind.title_field) {
        e.title = format!("{} without a name", kind.singular);
    }
    e.where_text = kind.where_text();
    e.policy.clone_from(&kind.policy);
    Some(e)
}

/// Writes up to `limit` documents matching `filter` again, in order of their ids. How many, and the last id. Those of
/// a portal that did not say yet what it is made of wait.
async fn renew(
    db: &Database,
    known: &Known,
    mut filter: Document,
    limit: i64,
) -> Db<(u64, Option<String>)> {
    filter.insert("portal", doc! { "$nin": known.all_unheard() });
    let rows: Vec<Document> = docs(db)
        .find(filter)
        .sort(doc! { "_id": 1 })
        .limit(limit)
        .await?
        .try_collect()
        .await?;
    let mut last = None;
    for d in &rows {
        let id = text(d, "_id").to_owned();
        if let Some(e) = renewed(known, d) {
            put(db, &e).await?;
        } else {
            docs(db).delete_one(doc! { "_id": &id }).await?;
            passages(db).delete_many(doc! { "doc": &id }).await?;
        }
        last = Some(id);
    }
    Ok((rows.len() as u64, last))
}

/// Records written by older definitions: nobody finds them until they are written again.
pub async fn renew_outdated(records: &Records) -> Db<u64> {
    let mut total = 0;
    loop {
        let known = known(records);
        let old = doc! { "deleted": false, "policy": { "$nin": known.policies() } };
        let (n, _) = renew(&records.db, &known, old, BATCH).await?;
        total += n;
        if n == 0 {
            return Ok(total);
        }
    }
}

/// Hourly: older definitions, old markers and passages a newer version of their record left behind.
pub async fn tidy(records: Records) -> Result<(), String> {
    let db = &records.db;
    let fail = |e: mongodb::error::Error| e.to_string();
    let renewed = renew_outdated(&records).await.map_err(fail)?;
    if renewed > 0 {
        tracing::info!(renewed, "wrote records again for changed definitions");
    }
    let old = DateTime::now().timestamp_millis() - MARKER_DAYS * DAY_MS;
    docs(db)
        .delete_many(doc! { "deleted": true, "eventAt": { "$lt": old } })
        .await
        .map_err(fail)?;
    let stale: Vec<Document> = passages(db)
        .aggregate([
            doc! { "$lookup": { "from": DOCS, "localField": "doc", "foreignField": "_id", "as": "d",
            "pipeline": [{ "$project": { "eventAt": 1 } }] } },
            doc! { "$match": { "$expr": { "$ne": [{ "$first": "$d.eventAt" }, "$eventAt"] } } },
            doc! { "$project": { "_id": 1 } },
            doc! { "$limit": 5000 },
        ])
        .await
        .map_err(fail)?
        .try_collect()
        .await
        .map_err(fail)?;
    let ids: Vec<Bson> = stale.iter().filter_map(|d| d.get("_id").cloned()).collect();
    if !ids.is_empty() {
        passages(db)
            .delete_many(doc! { "_id": { "$in": ids } })
            .await
            .map_err(fail)?;
    }
    crate::notes::empty_trash(db).await.map_err(fail)
}

/// The rebuild an admin starts: every record of the organization written again from what Intel keeps.
pub fn rebuild() -> JobKind {
    JobKind::new(REBUILD, |ctx: JobCtx| async move {
        let mut filter = doc! { "org": &ctx.org, "deleted": false };
        if let Some(after) = ctx.cursor.as_ref().and_then(Value::as_str) {
            filter.insert("_id", doc! { "$gt": after });
        }
        let (n, last) = renew(&ctx.records.db, &known(&ctx.records), filter, BATCH)
            .await
            .map_err(|e| e.to_string())?;
        Ok(match last {
            Some(id) => Step::more(json!(id)).succeeded(n),
            None => Step::done(),
        })
    })
}
