//! What people did with Intel, for owners and admins: an append-only list whose lines are chained by their hashes, so a
//! line that was changed or taken out in the database shows. It never holds the words of a question or a private note.

use crate::index::{now, text};
use crate::reach::{Reach, managers_only};
use crate::settings::STATE;
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use mongodb::{Collection, Database, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::mcp_access::hash;
use serde::Deserialize;
use serde_json::{Value, json};

pub const AUDIT: &str = "_audit";
const PAGE: u64 = 50;
/// How often a line is tried again when somebody else wrote one at the same moment.
const TRIES: usize = 20;

fn lines(db: &Database) -> Collection<Document> {
    db.collection(AUDIT)
}

pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    let by = |keys: Document| IndexModel::builder().keys(keys).build();
    lines(db)
        .create_indexes([
            by(doc! { "org": 1, "seq": -1 }),
            by(doc! { "org": 1, "action": 1, "seq": -1 }),
        ])
        .await
        .map(|_| ())
}

fn number(d: &Document, key: &str) -> i64 {
    d.get_i64(key).unwrap_or(0)
}

/// What a line says, with the hash of the line before it.
fn hash_of(d: &Document) -> String {
    let parts = json!([
        text(d, "prev"),
        text(d, "org"),
        number(d, "seq"),
        number(d, "at"),
        text(d, "by"),
        text(d, "action"),
        text(d, "detail"),
    ]);
    hash(&parts.to_string())
}

pub async fn append(
    db: &Database,
    org: &str,
    by: &str,
    action: &str,
    detail: &str,
) -> Result<(), mongodb::error::Error> {
    let mut tries = 0;
    let seq = loop {
        let before = lines(db)
            .find_one(doc! { "org": org })
            .sort(doc! { "seq": -1 })
            .await?
            .unwrap_or_default();
        let seq = number(&before, "seq") + 1;
        let mut line = doc! {
            "_id": format!("{org}|{seq}"), "org": org, "seq": seq, "at": now(),
            "by": by, "action": action, "detail": detail, "prev": text(&before, "hash"),
        };
        line.insert("hash", hash_of(&line));
        match lines(db).insert_one(&line).await {
            Ok(_) => break seq,
            Err(e) if tries < TRIES && e.to_string().contains("E11000") => tries += 1,
            Err(e) => return Err(e),
        }
    };
    // How many there are is kept apart too, so cutting off the end shows.
    db.collection::<Document>(STATE)
        .update_one(doc! { "_id": org }, doc! { "$max": { "auditLines": seq } })
        .upsert(true)
        .await
        .map(|_| ())
}

/// Writes a line. What was done stands even when its line fails.
pub async fn note(db: &Database, reach: &Reach, action: &str, detail: &str) {
    if let Err(e) = append(db, &reach.org, &reach.email, action, detail).await {
        tracing::error!(error = %e, action, "a line of the audit was not written");
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct Filter {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub page: u64,
}

pub async fn list(db: &Database, reach: &Reach, f: &Filter) -> ApiResult<Value> {
    managers_only(reach)?;
    let mut filter = doc! { "org": &reach.org };
    if !f.action.is_empty() {
        filter.insert("action", &f.action);
    }
    if !f.q.trim().is_empty() {
        let like = doc! { "$regex": regex::escape(f.q.trim()), "$options": "i" };
        filter.insert("$or", vec![doc! { "by": &like }, doc! { "detail": &like }]);
    }
    let total = lines(db).count_documents(filter.clone()).await?;
    let rows: Vec<Document> = lines(db)
        .find(filter)
        .sort(doc! { "seq": -1 })
        .skip(f.page * PAGE)
        .limit(50)
        .await?
        .try_collect()
        .await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|d| {
            json!({
                "seq": number(d, "seq"), "at": number(d, "at"), "by": text(d, "by"), "action": text(d, "action"),
                "detail": text(d, "detail"),
            })
        })
        .collect();
    Ok(json!({ "total": total, "page": f.page, "pageSize": PAGE, "items": items }))
}

/// Reads every line again: is each as it was written, and is none missing?
pub async fn check(db: &Database, reach: &Reach) -> ApiResult<Value> {
    managers_only(reach)?;
    let state = db
        .collection::<Document>(STATE)
        .find_one(doc! { "_id": &reach.org })
        .await?
        .unwrap_or_default();
    let mut rows = lines(db)
        .find(doc! { "org": &reach.org })
        .sort(doc! { "seq": 1 })
        .await?;
    let (mut seq, mut prev, mut ok) = (0, String::new(), true);
    while let Some(d) = rows.try_next().await? {
        ok = number(&d, "seq") == seq + 1
            && text(&d, "prev") == prev
            && text(&d, "hash") == hash_of(&d);
        if !ok {
            break;
        }
        seq += 1;
        text(&d, "hash").clone_into(&mut prev);
    }
    ok = ok && seq >= number(&state, "auditLines");
    Ok(json!({ "ok": ok, "lines": seq, "brokenAt": (!ok).then_some(seq + 1) }))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/intel/audit", get(list_route))
        .route("/o/{org}/intel/audit/check", get(check_route))
}

async fn list_route(
    State(s): State<AppState>,
    reach: Reach,
    Query(f): Query<Filter>,
) -> ApiResult<Json<Value>> {
    Ok(Json(list(&s.records.db, &reach, &f).await?))
}

async fn check_route(State(s): State<AppState>, reach: Reach) -> ApiResult<Json<Value>> {
    Ok(Json(check(&s.records.db, &reach).await?))
}
