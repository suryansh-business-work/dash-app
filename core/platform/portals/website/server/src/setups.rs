//! The one setup of an organization for a part of this portal (gigs, partner pages): read, saved without writing over
//! someone else's, and told again.

use futures::TryStreamExt;
use mongodb::bson::{Document, doc, from_document, to_document};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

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

/// Puts `next` in the place of version `before` (0: there was none). Answers whether it still was that version.
pub async fn replace<T: Serialize>(
    records: &Records,
    table: &str,
    org: &str,
    before: i64,
    next: &T,
) -> ApiResult<bool> {
    let mut row = to_document(next).map_err(|e| ApiError::internal(&e))?;
    let table = records.db.collection::<Document>(table);
    if before == 0 {
        row.insert("_id", org);
        return match table.insert_one(row).await {
            Err(e) if e.to_string().contains("E11000") => Ok(false),
            done => Ok(done.map(|_| true)?),
        };
    }
    let mine = doc! { "_id": org, "version": before };
    Ok(table.replace_one(mine, row).await?.matched_count == 1)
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
