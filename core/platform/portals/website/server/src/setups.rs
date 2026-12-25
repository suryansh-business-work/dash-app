//! The one setup of an organization for a part of this portal (gigs, partner pages): read, saved without writing over
//! someone else's, and told again.

use axum::http::StatusCode;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc, from_document, to_document};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

fn conflict() -> ApiError {
    let message = "Someone else changed the settings a moment ago. Load them again.";
    ApiError::new(StatusCode::CONFLICT, message)
}

pub async fn load<T>(records: &Records, table: &str, org: &str) -> ApiResult<T>
where
    T: DeserializeOwned + Default + Send + Sync,
{
    let table = records.db.collection::<T>(table);
    Ok(table
        .find_one(doc! { "_id": org })
        .await?
        .unwrap_or_default())
}

/// The setup as it is with its version, and with what `set` names over it as the next one. `version` (of the last read)
/// refuses a change over someone else's.
pub async fn changed<T>(
    records: &Records,
    table: &str,
    org: &str,
    set: &Map<String, Value>,
    version: Option<i64>,
) -> ApiResult<(T, i64, T)>
where
    T: Serialize + DeserializeOwned + Default + Send + Sync,
{
    let before: T = load(records, table, org).await?;
    let mut whole = json!(before).as_object().cloned().unwrap_or_default();
    let at = whole.get("version").and_then(Value::as_i64).unwrap_or(0);
    if version.is_some_and(|v| v != at) {
        return Err(conflict());
    }
    whole.extend(set.clone());
    whole.insert("version".into(), json!(at + 1));
    let next = crate::gigs::read(&whole)?;
    Ok((before, at, next))
}

/// Puts `next` in the place of version `before` (0: there was none), refusing when it no longer is that version.
pub async fn replace<T: Serialize>(
    records: &Records,
    table: &str,
    org: &str,
    before: i64,
    next: &T,
) -> ApiResult<()> {
    let mut row = to_document(next).map_err(|e| ApiError::internal(&e))?;
    let table = records.db.collection::<Document>(table);
    if before == 0 {
        row.insert("_id", org);
        return match table.insert_one(row).await {
            Err(e) if e.to_string().contains("E11000") => Err(conflict()),
            done => Ok(done.map(|_| ())?),
        };
    }
    let mine = doc! { "_id": org, "version": before };
    match table.replace_one(mine, row).await?.matched_count {
        0 => Err(conflict()),
        _ => Ok(()),
    }
}

/// The setup of every organization that has one.
pub async fn all<T: DeserializeOwned>(
    records: &Records,
    table: &str,
) -> ApiResult<Vec<(String, T)>> {
    let table = records.db.collection::<Document>(table);
    let rows: Vec<Document> = table.find(doc! {}).await?.try_collect().await?;
    let mut out = Vec::new();
    for row in rows {
        let org = row.get_str("_id").unwrap_or_default().to_owned();
        out.push((org, from_document(row).map_err(|e| ApiError::internal(&e))?));
    }
    Ok(out)
}

/// Writes into `answer` how it went. What is ours to mend stays an error, so that the event comes again.
pub fn answered(mut answer: Value, done: ApiResult<()>) -> ApiResult<Value> {
    match done {
        Ok(()) => answer["ok"] = json!(true),
        Err(e) if e.status.is_server_error() => return Err(e),
        Err(e) => {
            answer["ok"] = json!(false);
            answer["problem"] = json!(e.message);
            answer["fields"] = e.extra.map_or(Value::Null, |(_, fields)| fields);
        }
    }
    Ok(answer)
}
