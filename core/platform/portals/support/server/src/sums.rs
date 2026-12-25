//! The small sum the help page can ask before a form is taken (Settings, `sum` among the extras): it stops robots that leave the
//! hidden box empty, without telling another company who visits. A sum is good for an hour and for one try.

use crate::routes::field_error;
use crate::rules::{Settings, now_ms};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use portal_engine::seal;
use serde_json::{Value, json};
use std::time::Duration;

const SUMS: &str = "support_sums";
const VALID_MS: i64 = 3_600_000;

fn sums(records: &Records) -> Collection<Document> {
    records.db.collection(SUMS)
}

pub async fn init(records: &Records) -> Result<(), String> {
    let gone = IndexOptions::builder().expire_after(Duration::ZERO).build();
    let index = IndexModel::builder()
        .keys(doc! { "expireAt": 1 })
        .options(gone)
        .build();
    let made = sums(records).create_index(index).await;
    made.map(|_| ()).map_err(|e| e.to_string())
}

/// A new sum to show.
pub async fn new(records: &Records, org: &str) -> ApiResult<Value> {
    let id = seal::token(18);
    let digit = |at: usize| i64::from(id.as_bytes()[at] % 9) + 1;
    let (a, b) = (digit(0), digit(1));
    let until = DateTime::from_millis(now_ms() + VALID_MS);
    sums(records)
        .insert_one(doc! { "_id": &id, "orgId": org, "right": a + b, "expireAt": until })
        .await?;
    Ok(json!({ "id": id, "question": format!("How much is {a} plus {b}?") }))
}

/// Checks the answer to the sum `id` when Settings ask for one. Right or wrong, the sum is used up.
pub async fn check(
    records: &Records,
    org: &str,
    s: &Settings,
    id: &str,
    answer: &str,
) -> ApiResult<()> {
    if !s.offers("sum") {
        return Ok(());
    }
    let open = doc! { "_id": id, "orgId": org, "expireAt": { "$gt": DateTime::now() } };
    let asked = sums(records).find_one_and_delete(open).await?;
    let right = asked.and_then(|d| d.get_i64("right").ok());
    if right.is_some() && answer.trim().parse().ok() == right {
        return Ok(());
    }
    Err(field_error(
        "sumAnswer",
        "That is not the sum. Try the new one.",
    ))
}
