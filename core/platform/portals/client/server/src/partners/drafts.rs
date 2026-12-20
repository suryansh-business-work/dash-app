//! An application somebody has not finished. It is kept only when they ask for it, after their code proved the address,
//! for a month, and nobody but the holder of a key for that address gets it: not the organization either. Files stay a
//! day like every file nobody sent yet.

use super::apply::Application;
use super::{DAY, DRAFTS, Form, coll, now, text, uploads};
use crate::store::field_error;
use mongodb::bson::{DateTime, doc};
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use portal_engine::values::stamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const DAYS: i64 = 30;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The answers as JSON text: their keys are the organization's own.
    draft: String,
    made: Option<DateTime>,
}

fn id(org: &str, email: &str) -> String {
    format!("{org}:{email}")
}

/// Keeps what was filled in so far. Only lengths are checked: the rest is when it is sent.
pub async fn keep(
    records: &Records,
    org: &str,
    email: &str,
    form: &Form,
    b: &Application,
) -> ApiResult<()> {
    let mut answers = Map::new();
    for q in &form.questions {
        if let Some(said) = b.answers.get(&q.key).and_then(Value::as_str) {
            let key = format!("answers.{}", q.key);
            answers.insert(q.key.clone(), json!(text(&key, said, 4000, None)?));
        }
    }
    if b.files.len() > uploads::MAX_FILES {
        let m = format!("Add at most {} files.", uploads::MAX_FILES);
        return Err(field_error("files", m));
    }
    let draft = json!({
        "kind": text("kind", &b.kind, 100, None)?, "name": text("name", &b.name, 120, None)?,
        "company": text("company", &b.company, 160, None)?, "phone": text("phone", &b.phone, 30, None)?,
        "answers": answers, "files": b.files,
    });
    let row = doc! {
        "orgId": org, "email": email, "draft": draft.to_string(), "made": DateTime::now(),
        "until": DateTime::from_millis(now() + DAYS * DAY),
    };
    let one = doc! { "_id": id(org, email) };
    coll(records, DRAFTS)
        .replace_one(one, row)
        .upsert(true)
        .await?;
    Ok(())
}

/// The draft of this address with the files that are still there.
pub async fn read(records: &Records, org: &str, email: &str) -> ApiResult<Value> {
    let mine = doc! { "_id": id(org, email), "orgId": org, "until": { "$gt": DateTime::now() } };
    let kept = records.db.collection::<Kept>(DRAFTS).find_one(mine).await?;
    let Some(kept) = kept else {
        return Ok(Value::Null);
    };
    let mut draft: Value = serde_json::from_str(&kept.draft).unwrap_or_default();
    let files: Vec<String> = serde_json::from_value(draft["files"].take()).unwrap_or_default();
    let there = uploads::sent_by(records, org, email, &files).await?;
    draft["files"] = there.into_iter().flatten().collect();
    draft["savedAt"] = json!(kept.made.map(stamp));
    Ok(draft)
}

pub async fn forget(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    let mine = doc! { "_id": id(org, email), "orgId": org };
    coll(records, DRAFTS).delete_one(mine).await?;
    Ok(())
}
