//! The warm-up log: one row for every mail and every answer the pool tried to send, whether it went, and where the
//! receiving mailbox found it. It is a collection of its own (`_warmup_log`) and not a module: a busy pool writes
//! thousands of rows a day, none of them is edited by a person, and rows are forgotten after four months.

use super::pool::Week;
use super::provider::placement_of;
use crate::rules::iso;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, Cursor, IndexModel};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

pub const LOG: &str = "_warmup_log";
/// How long a row is kept.
const KEEP: Duration = Duration::from_secs(120 * 86_400);
pub const KINDS: [&str; 2] = ["send", "reply"];
pub const STATUSES: [&str; 3] = ["sent", "failed", "skipped"];
pub const PLACEMENTS: [&str; 6] = [
    "pending",
    "inbox",
    "promotions",
    "other-tab",
    "spam",
    "not-found",
];
const SORTS: [&str; 6] = [
    "sentAt",
    "fromEmail",
    "toEmail",
    "kind",
    "status",
    "placement",
];
const PAGE_SIZES: [i64; 4] = [10, 25, 50, 100];

pub fn coll(records: &Records) -> Collection<Document> {
    records.db.collection::<Document>(LOG)
}

pub async fn ensure_indexes(records: &Records) -> Result<(), String> {
    let c = coll(records);
    let forget = IndexOptions::builder().expire_after(KEEP).build();
    let indexes = [
        IndexModel::builder()
            .keys(doc! { "sentAt": 1 })
            .options(forget)
            .build(),
        IndexModel::builder()
            .keys(doc! { "orgId": 1, "sentAt": -1 })
            .build(),
        IndexModel::builder()
            .keys(doc! { "orgId": 1, "toMailbox": 1, "status": 1, "placement": 1 })
            .build(),
        IndexModel::builder()
            .keys(doc! { "orgId": 1, "fromMailbox": 1, "sentAt": -1 })
            .build(),
    ];
    for index in indexes {
        c.create_index(index).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Reads a cursor to its end.
pub async fn read(mut cursor: Cursor<Document>) -> ApiResult<Vec<Document>> {
    let mut out = Vec::new();
    while cursor.advance().await? {
        out.push(cursor.deserialize_current()?);
    }
    Ok(out)
}

/// A mail or answer the pool has just tried to send.
#[derive(Debug, Clone)]
pub struct New {
    pub kind: &'static str,
    pub from_mailbox: String,
    pub from_email: String,
    pub to_mailbox: String,
    pub to_email: String,
    pub subject: String,
    pub status: &'static str,
    pub error: String,
    pub tag: String,
    pub code: String,
    pub sent_ms: i64,
}

/// One row as the engine reads it back.
#[derive(Debug, Clone)]
pub struct Row {
    pub id: String,
    pub kind: String,
    pub from_mailbox: String,
    pub tag: String,
    pub code: String,
    pub sent_ms: i64,
}

fn text(d: &Document, k: &str) -> String {
    d.get_str(k).unwrap_or_default().to_owned()
}

fn at(d: &Document, k: &str) -> Option<i64> {
    d.get_datetime(k).ok().map(|t| t.timestamp_millis())
}

/// Writes the row of a mail. One that did not go, or never was written, can never be found: it is not waiting.
pub async fn insert(records: &Records, org: &str, n: &New) -> ApiResult<String> {
    let id = mongodb::bson::oid::ObjectId::new().to_hex();
    let placement = if n.status == "sent" {
        "pending"
    } else {
        "not-found"
    };
    let row = doc! {
        "_id": &id, "orgId": org, "kind": n.kind, "fromMailbox": &n.from_mailbox, "fromEmail": &n.from_email,
        "toMailbox": &n.to_mailbox, "toEmail": &n.to_email, "subject": &n.subject, "status": n.status,
        "error": &n.error, "placement": placement, "opened": false, "rescued": false, "important": false,
        "replied": false, "tag": &n.tag, "code": &n.code, "sentAt": DateTime::from_millis(n.sent_ms),
    };
    coll(records).insert_one(row).await?;
    Ok(id)
}

pub async fn set(records: &Records, org: &str, id: &str, set: Document) -> ApiResult<()> {
    coll(records)
        .update_one(doc! { "_id": id, "orgId": org }, doc! { "$set": set })
        .await?;
    Ok(())
}

/// The mails sent to a mailbox before `before_ms` that are not found yet, oldest first. A mail sent a moment ago has
/// not arrived.
pub async fn pending_for(
    records: &Records,
    org: &str,
    mailbox: &str,
    most: i64,
    before_ms: i64,
) -> ApiResult<Vec<Row>> {
    let filter = doc! { "orgId": org, "toMailbox": mailbox, "status": "sent", "placement": "pending",
    "sentAt": { "$lt": DateTime::from_millis(before_ms) } };
    let cursor = coll(records)
        .find(filter)
        .sort(doc! { "sentAt": 1 })
        .limit(most)
        .await?;
    Ok(read(cursor)
        .await?
        .iter()
        .map(|d| Row {
            id: text(d, "_id"),
            kind: text(d, "kind"),
            from_mailbox: text(d, "fromMailbox"),
            tag: text(d, "tag"),
            code: text(d, "code"),
            sent_ms: at(d, "sentAt").unwrap_or(0),
        })
        .collect())
}

/// How many new mails each mailbox has sent, or tried to, since `since_ms`.
pub async fn sent_since(
    records: &Records,
    org: &str,
    since_ms: i64,
) -> ApiResult<HashMap<String, i64>> {
    let pipeline = vec![
        doc! { "$match": { "orgId": org, "kind": "send", "sentAt": { "$gte": DateTime::from_millis(since_ms) } } },
        doc! { "$group": { "_id": "$fromMailbox", "n": { "$sum": 1 } } },
    ];
    let rows = read(coll(records).aggregate(pipeline).await?).await?;
    Ok(rows
        .iter()
        .map(|d| (text(d, "_id"), whole(d, "n")))
        .collect())
}

fn whole(d: &Document, k: &str) -> i64 {
    super::settings::number(d.get(k)).unwrap_or(0)
}

/// What each mailbox's sent mail since `since_ms` did, as the Mailboxes table shows it.
pub async fn weeks(
    records: &Records,
    org: &str,
    since_ms: i64,
) -> ApiResult<HashMap<String, Week>> {
    let is = |p: &[&str]| doc! { "$cond": [{ "$in": ["$placement", p.to_vec()] }, 1, 0] };
    let pipeline = vec![
        doc! { "$match": { "orgId": org, "status": "sent", "sentAt": { "$gte": DateTime::from_millis(since_ms) } } },
        doc! { "$group": { "_id": "$fromMailbox", "sent": { "$sum": 1 },
        "inbox": { "$sum": is(&["inbox", "promotions", "other-tab"]) }, "spam": { "$sum": is(&["spam"]) },
        "replies": { "$sum": { "$cond": [{ "$eq": ["$kind", "reply"] }, 1, 0] } } } },
    ];
    let rows = read(coll(records).aggregate(pipeline).await?).await?;
    Ok(rows
        .iter()
        .map(|d| {
            let week = Week {
                sent: whole(d, "sent"),
                inbox: whole(d, "inbox"),
                spam: whole(d, "spam"),
                replies: whole(d, "replies"),
            };
            (text(d, "_id"), week)
        })
        .collect())
}

/// Sent mail of each mailbox since `since_ms` by where it was found.
pub async fn placements(
    records: &Records,
    org: &str,
    since_ms: i64,
) -> ApiResult<HashMap<String, HashMap<String, i64>>> {
    let pipeline = vec![
        doc! { "$match": { "orgId": org, "status": "sent", "sentAt": { "$gte": DateTime::from_millis(since_ms) } } },
        doc! { "$group": { "_id": { "from": "$fromMailbox", "placement": "$placement" }, "n": { "$sum": 1 } } },
    ];
    let rows = read(coll(records).aggregate(pipeline).await?).await?;
    let mut out: HashMap<String, HashMap<String, i64>> = HashMap::new();
    for d in &rows {
        let Ok(key) = d.get_document("_id") else {
            continue;
        };
        out.entry(text(key, "from"))
            .or_default()
            .insert(text(key, "placement"), whole(d, "n"));
    }
    Ok(out)
}

/// Sends and failures of each mailbox: `(mailbox, since)` says from when each one counts.
pub async fn failures(
    records: &Records,
    org: &str,
    from: &[(String, i64)],
) -> ApiResult<HashMap<String, (i64, i64)>> {
    if from.is_empty() {
        return Ok(HashMap::new());
    }
    let any: Vec<Document> = from
        .iter()
        .map(|(m, s)| doc! { "fromMailbox": m, "sentAt": { "$gte": DateTime::from_millis(*s) } })
        .collect();
    let pipeline = vec![
        doc! { "$match": { "orgId": org, "status": { "$in": ["sent", "failed"] }, "$or": any } },
        doc! { "$group": { "_id": "$fromMailbox", "attempts": { "$sum": 1 },
        "failed": { "$sum": { "$cond": [{ "$eq": ["$status", "failed"] }, 1, 0] } } } },
    ];
    let rows = read(coll(records).aggregate(pipeline).await?).await?;
    Ok(rows
        .iter()
        .map(|d| (text(d, "_id"), (whole(d, "attempts"), whole(d, "failed"))))
        .collect())
}

/// Forgets what a mailbox sent and received. How many rows went.
pub async fn forget(records: &Records, org: &str, mailbox: &str) -> ApiResult<u64> {
    let gone = coll(records)
        .delete_many(
            doc! { "orgId": org, "$or": [{ "fromMailbox": mailbox }, { "toMailbox": mailbox }] },
        )
        .await?;
    Ok(gone.deleted_count)
}

/// What a person asks of the log.
#[derive(Debug, Clone, Default)]
pub struct Query {
    pub search: String,
    pub kind: String,
    pub status: String,
    pub placement: String,
    pub from_email: String,
    pub to_email: String,
    /// Only rows sent from this moment.
    pub from_ms: Option<i64>,
    /// Only rows sent before this moment.
    pub to_ms: Option<i64>,
    pub page: i64,
    pub page_size: i64,
    pub sort: String,
    pub descending: bool,
}

impl Query {
    /// From the parameters of a request; a wrong one is refused with its name.
    pub fn from_params(p: &HashMap<String, String>) -> ApiResult<Query> {
        let get = |k: &str| p.get(k).map(|v| v.trim().to_owned()).unwrap_or_default();
        let one_of = |k: &str, allowed: &[&str]| -> ApiResult<String> {
            let v = get(k);
            if v.is_empty() || allowed.contains(&v.as_str()) {
                Ok(v)
            } else {
                Err(crate::routes::invalid(&[(
                    k,
                    format!("Use one of: {}.", allowed.join(", ")),
                )]))
            }
        };
        let moment = |k: &str| -> ApiResult<Option<i64>> {
            let v = get(k);
            if v.is_empty() {
                return Ok(None);
            }
            crate::rules::millis(&v).map(Some).ok_or_else(|| {
                crate::routes::invalid(&[(k, "Use a moment like 2026-12-01T00:00:00Z.".to_owned())])
            })
        };
        let size = get("pageSize").parse::<i64>().unwrap_or(25);
        Ok(Query {
            search: get("search"),
            kind: one_of("kind", &KINDS)?,
            status: one_of("status", &STATUSES)?,
            placement: one_of("placement", &PLACEMENTS)?,
            from_email: get("fromEmail"),
            to_email: get("toEmail"),
            from_ms: moment("from")?,
            to_ms: moment("to")?,
            page: get("page").parse::<i64>().unwrap_or(1).max(1),
            page_size: if PAGE_SIZES.contains(&size) { size } else { 25 },
            sort: one_of("sort", &SORTS)?,
            descending: get("dir") != "asc",
        })
    }

    fn filter(&self, org: &str) -> Document {
        let mut f = doc! { "orgId": org };
        for (key, value) in [
            ("kind", &self.kind),
            ("status", &self.status),
            ("placement", &self.placement),
        ] {
            if !value.is_empty() {
                f.insert(key, value);
            }
        }
        for (key, value) in [("fromEmail", &self.from_email), ("toEmail", &self.to_email)] {
            if !value.is_empty() {
                f.insert(
                    key,
                    doc! { "$regex": regex::escape(value), "$options": "i" },
                );
            }
        }
        if !self.search.is_empty() {
            let like = doc! { "$regex": regex::escape(&self.search), "$options": "i" };
            let fields = ["fromEmail", "toEmail", "subject", "error"];
            let any: Vec<Document> = fields.iter().map(|k| doc! { *k: like.clone() }).collect();
            f.insert("$or", any);
        }
        let mut when = Document::new();
        if let Some(t) = self.from_ms {
            when.insert("$gte", DateTime::from_millis(t));
        }
        if let Some(t) = self.to_ms {
            when.insert("$lt", DateTime::from_millis(t));
        }
        if !when.is_empty() {
            f.insert("sentAt", when);
        }
        f
    }
}

/// One row as a person sees it.
pub fn show(d: &Document) -> Value {
    let flag = |k: &str| d.get_bool(k).unwrap_or(false);
    json!({
        "id": text(d, "_id"), "kind": text(d, "kind"), "fromEmail": text(d, "fromEmail"), "toEmail": text(d, "toEmail"),
        "subject": text(d, "subject"), "status": text(d, "status"), "error": text(d, "error"),
        "placement": text(d, "placement"), "opened": flag("opened"), "rescued": flag("rescued"),
        "important": flag("important"), "replied": flag("replied"), "sentAt": at(d, "sentAt").map(iso),
        "checkedAt": at(d, "checkedAt").map(iso),
    })
}

/// A page of the log.
pub async fn list(records: &Records, org: &str, q: &Query) -> ApiResult<Value> {
    let filter = q.filter(org);
    let total = coll(records).count_documents(filter.clone()).await?;
    let sort = if q.sort.is_empty() {
        "sentAt"
    } else {
        q.sort.as_str()
    };
    let dir = if q.descending { -1 } else { 1 };
    let skip = u64::try_from((q.page - 1) * q.page_size)
        .map_err(|_| ApiError::bad_request("Page out of range."))?;
    let cursor = coll(records)
        .find(filter)
        .sort(doc! { sort: dir, "_id": dir })
        .skip(skip)
        .limit(q.page_size)
        .await?;
    let items: Vec<Value> = read(cursor).await?.iter().map(show).collect();
    Ok(json!({ "items": items, "total": total, "page": q.page, "pageSize": q.page_size }))
}

/// A mail found at a receiver is filed where Gmail put it.
pub fn found_set(labels: &[String], id: &str, thread: &str, now_ms: i64) -> Document {
    let placement = placement_of(labels);
    doc! {
        "gmailId": id, "threadId": thread, "placement": placement, "opened": true,
        "rescued": placement == "spam", "important": true, "checkedAt": DateTime::from_millis(now_ms),
    }
}
