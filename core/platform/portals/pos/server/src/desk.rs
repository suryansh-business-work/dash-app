//! What every part of the counter stands on: who acts in which organization, reading and writing records, money in
//! minor units (paise, cents) so sums are exact, and the numbers bills count up.

use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::writes;
use serde_json::{Map, Value};

pub type Values = Map<String, Value>;

/// The organization, the person (or device) who acts, and whether they run the organization.
pub struct Desk<'a> {
    pub r: &'a Records,
    pub org: &'a str,
    pub who: Actor,
    pub boss: bool,
}

pub fn text<'a>(v: &'a Values, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub fn num(v: &Values, key: &str) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

pub fn flag(v: &Values, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// An amount as whole minor units.
#[allow(clippy::cast_possible_truncation)]
pub fn minor(amount: f64) -> i64 {
    (amount * 100.0).round() as i64
}

/// Minor units as the amount a currency field holds.
#[allow(clippy::cast_precision_loss)]
pub fn major(cents: i64) -> f64 {
    cents as f64 / 100.0
}

pub fn now_iso() -> String {
    DateTime::now()
        .try_to_rfc3339_string()
        .unwrap_or_default()
        .chars()
        .take(19)
        .collect::<String>()
        + "Z"
}

pub fn now_ms() -> i64 {
    DateTime::now().timestamp_millis()
}

pub fn bad(field: &str, message: impl Into<String>) -> ApiError {
    ApiError::invalid([(field.to_owned(), message.into())].into())
}

/// 409: what is asked cannot be done the way things stand.
pub fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(axum::http::StatusCode::CONFLICT, message)
}

pub fn values(v: Value) -> Values {
    match v {
        Value::Object(m) => m,
        _ => Values::new(),
    }
}

impl Desk<'_> {
    pub fn email(&self) -> &str {
        &self.who.email
    }

    pub fn boss_only(&self, what: &str) -> ApiResult<()> {
        if self.boss {
            Ok(())
        } else {
            Err(ApiError::forbidden(format!(
                "Only owners and admins can {what}."
            )))
        }
    }

    pub fn currency(&self) -> String {
        self.r.currency(self.org)
    }

    pub fn money(&self, cents: i64) -> String {
        portal_engine::money::money(major(cents), &self.currency())
    }

    pub async fn get(&self, module: &str, id: &str) -> ApiResult<RecordView> {
        writes::live(self.r, self.org, module, id).await
    }

    /// The record `id` names, if it names a live one.
    pub async fn maybe(&self, module: &str, id: &str) -> ApiResult<Option<RecordView>> {
        if id.is_empty() {
            return Ok(None);
        }
        Ok(self
            .r
            .get(self.org, module, id)
            .await?
            .filter(|r| r.deleted_at.is_none()))
    }

    /// Live records that match (keys as stored, `values.status`), newest first, at most 5000.
    pub async fn find(&self, module: &str, matching: Document) -> ApiResult<Vec<RecordView>> {
        let mut filter = doc! { "orgId": self.org, "deletedAt": Bson::Null };
        filter.extend(matching);
        let mut cursor = self
            .r
            .coll(module)
            .find(filter)
            .sort(doc! { "createdAt": -1 })
            .limit(5000)
            .await?;
        let mut found = Vec::new();
        while cursor.advance().await? {
            found.push(RecordView::from_doc(&cursor.deserialize_current()?));
        }
        Ok(found)
    }

    pub async fn make(
        &self,
        module: &str,
        v: &Values,
        source: Option<String>,
    ) -> ApiResult<RecordView> {
        self.r.create(self.org, module, v, source, &self.who).await
    }

    /// `rec` with `set` over its values; 409 when somebody changed it since it was read.
    pub async fn change(
        &self,
        module: &str,
        rec: &RecordView,
        set: Values,
    ) -> ApiResult<RecordView> {
        writes::save(self.r, self.org, module, rec, set, self.email()).await
    }

    /// The part of a record that is not a plain field (the lines of a bill, the hash of a PIN).
    pub async fn detail(&self, module: &str, id: &str) -> ApiResult<Document> {
        let found = self
            .r
            .coll(module)
            .find_one(doc! { "_id": id, "orgId": self.org })
            .await?;
        Ok(found
            .and_then(|d| d.get_document("detail").ok().cloned())
            .unwrap_or_default())
    }

    pub async fn put_detail(&self, module: &str, id: &str, detail: Document) -> ApiResult<()> {
        self.r
            .coll(module)
            .update_one(
                doc! { "_id": id, "orgId": self.org },
                doc! { "$set": { "detail": detail } },
            )
            .await?;
        Ok(())
    }

    /// The next number of a series, from 1: `BILL-00007`.
    pub async fn number(&self, series: &str) -> ApiResult<String> {
        let counted = self
            .r
            .db
            .collection::<Document>("_pos_counters")
            .find_one_and_update(
                doc! { "_id": format!("{}/{series}", self.org) },
                doc! { "$inc": { "n": 1_i64 } },
            )
            .upsert(true)
            .return_document(ReturnDocument::After)
            .await?;
        let n = counted.and_then(|d| d.get_i64("n").ok()).unwrap_or(1);
        Ok(format!("{series}-{n:05}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_values_and_counts_money_exactly() {
        let v = values(json!({ "a": "x", "n": 19.99, "y": true }));
        assert_eq!((text(&v, "a"), text(&v, "z")), ("x", ""));
        assert_eq!((num(&v, "n"), num(&v, "z")), (19.99, 0.0));
        assert!(flag(&v, "y") && !flag(&v, "a"));
        assert_eq!((minor(19.99), major(1999), minor(0.5)), (1999, 19.99, 50));
        assert!(values(json!(3)).is_empty());
        assert!(now_iso().ends_with('Z') && now_iso().len() == 20);
        assert!(now_ms() > 0);
    }
}
