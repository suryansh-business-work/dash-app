//! What every rule of this portal stands on: reading values, money in whole paise so sums are exact, days, records
//! of one organization, numbers that count up, and messages Communications sends.
//!
//! A record may carry a `detail` document beside its `values` for what is not a plain field: the lines of a cost
//! sheet, the log of a booking, how a receipt was set against the dues. The engine leaves `detail` alone and no event
//! holds it.

use futures::TryStreamExt;
use mongodb::bson::{self, Bson, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::mail::escape;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::writes;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::fmt::Write;

pub type Values = Map<String, Value>;

/// Reading plain values: what is missing is empty, zero or no.
pub trait Read {
    fn s(&self, key: &str) -> &str;
    fn f(&self, key: &str) -> f64;
    fn int(&self, key: &str) -> i64;
    fn on(&self, key: &str) -> bool;
    /// Money in whole paise (hundredths), so that sums are exact.
    fn paise(&self, key: &str) -> i64;
    fn list(&self, key: &str) -> Vec<String>;
}

impl Read for Values {
    fn s(&self, key: &str) -> &str {
        self.get(key).and_then(Value::as_str).unwrap_or_default()
    }
    fn f(&self, key: &str) -> f64 {
        self.get(key).and_then(Value::as_f64).unwrap_or(0.0)
    }
    #[allow(clippy::cast_possible_truncation)]
    fn int(&self, key: &str) -> i64 {
        self.f(key).round() as i64
    }
    fn on(&self, key: &str) -> bool {
        self.get(key) == Some(&Value::Bool(true))
    }
    fn paise(&self, key: &str) -> i64 {
        paise_of(self.f(key))
    }
    fn list(&self, key: &str) -> Vec<String> {
        let items = self.get(key).and_then(Value::as_array);
        items
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[allow(clippy::cast_possible_truncation)]
pub fn paise_of(amount: f64) -> i64 {
    (amount * 100.0).round() as i64
}

/// Paise as the amount a currency field holds.
#[allow(clippy::cast_precision_loss)]
pub fn rupees(paise: i64) -> Value {
    json!(paise as f64 / 100.0)
}

/// `percent` of an amount in paise, rounded to the paisa.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub fn share(paise: i64, percent: f64) -> i64 {
    (paise as f64 * percent / 100.0).round() as i64
}

/// An amount in paise as people read it, in the organization's currency.
#[allow(clippy::cast_precision_loss)]
pub fn money(paise: i64, currency: &str) -> String {
    portal_engine::money::money(paise as f64 / 100.0, currency)
}

pub fn values(v: Value) -> Values {
    match v {
        Value::Object(m) => m,
        _ => Values::new(),
    }
}

pub fn now_ms() -> i64 {
    DateTime::now().timestamp_millis()
}

/// A moment as records keep it, in whole seconds.
pub fn iso(ms: i64) -> String {
    let at = DateTime::from_millis(ms.div_euclid(1000) * 1000);
    at.try_to_rfc3339_string().unwrap_or_default()
}

pub fn ms_of(text: &str) -> Option<i64> {
    DateTime::parse_rfc3339_str(text)
        .ok()
        .map(|d| d.timestamp_millis())
}

/// Today in UTC, `YYYY-MM-DD`.
pub fn today() -> String {
    iso(now_ms())[..10].to_owned()
}

pub fn bad(field: &str, message: impl Into<String>) -> ApiError {
    ApiError::invalid([(field.to_owned(), message.into())].into())
}

/// 409: what is asked cannot be done the way things stand.
pub fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(axum::http::StatusCode::CONFLICT, message)
}

/// Which organization, who acts, and whether they run it (owner, admin or platform admin).
pub struct Cx<'a> {
    pub r: &'a Records,
    pub org: &'a str,
    pub who: Actor,
    pub boss: bool,
}

const COUNTERS: &str = "_realstate_counters";

impl Cx<'_> {
    pub fn email(&self) -> &str {
        &self.who.email
    }

    pub fn boss_only(&self, what: &str) -> ApiResult<()> {
        if self.boss {
            return Ok(());
        }
        Err(ApiError::forbidden(format!(
            "Only owners and admins can {what}."
        )))
    }

    pub fn currency(&self) -> String {
        self.r.currency(self.org)
    }

    pub fn money(&self, paise: i64) -> String {
        money(paise, &self.currency())
    }

    /// A record that is not in the trash, or 404.
    pub async fn get(&self, module: &str, id: &str) -> ApiResult<RecordView> {
        writes::live(self.r, self.org, module, id).await
    }

    /// The record a reference names, if it names one.
    pub async fn opt(&self, module: &str, id: &str) -> ApiResult<Option<RecordView>> {
        if id.is_empty() {
            return Ok(None);
        }
        let found = self.r.get(self.org, module, id).await?;
        Ok(found.filter(|r| r.deleted_at.is_none()))
    }

    /// One field of the record a reference names, or nothing.
    pub async fn label(&self, module: &str, id: &str, field: &str) -> ApiResult<String> {
        Ok(self
            .opt(module, id)
            .await?
            .map(|x| x.values.s(field).to_owned())
            .unwrap_or_default())
    }

    /// Live records of a module that match (keys as stored: `values.status`), at most 5000.
    pub async fn find(
        &self,
        module: &str,
        matching: Document,
        sort: Document,
    ) -> ApiResult<Vec<RecordView>> {
        let mut filter = doc! { "orgId": self.org, "deletedAt": Bson::Null };
        filter.extend(matching);
        let coll = self.r.coll(module);
        let found = coll.find(filter).sort(sort).limit(5000);
        let docs: Vec<Document> = found.await?.try_collect().await?;
        Ok(docs.iter().map(RecordView::from_doc).collect())
    }

    pub async fn create(&self, module: &str, v: Values) -> ApiResult<RecordView> {
        self.r.create(self.org, module, &v, None, &self.who).await
    }

    /// A record made once for a source (`realstate.qpr:<project>:<quarter>`): the one made before when there is one.
    pub async fn once(&self, module: &str, source: &str, v: Values) -> ApiResult<RecordView> {
        if let Some(made) = self.r.find_by_source(self.org, module, source).await? {
            return Ok(made);
        }
        let source = Some(source.to_owned());
        self.r.create(self.org, module, &v, source, &self.who).await
    }

    /// `rec` with `set` over its values; 409 when somebody changed it since it was read. This is the lock of a unit:
    /// of two people who read the same version, only one saves.
    pub async fn save(&self, module: &str, rec: &RecordView, set: Values) -> ApiResult<RecordView> {
        let changed = set
            .iter()
            .any(|(k, v)| rec.values.get(k).unwrap_or(&Value::Null) != v);
        if !changed {
            return Ok(rec.clone());
        }
        writes::save(self.r, self.org, module, rec, set, self.email()).await
    }

    pub async fn detail<T: DeserializeOwned + Default>(
        &self,
        module: &str,
        id: &str,
    ) -> ApiResult<T> {
        let found = self
            .r
            .coll(module)
            .find_one(doc! { "_id": id, "orgId": self.org })
            .await?;
        match found.as_ref().and_then(|d| d.get_document("detail").ok()) {
            Some(d) => bson::from_document(d.clone()).map_err(|e| ApiError::internal(&e)),
            None => Ok(T::default()),
        }
    }

    pub async fn set_detail<T: Serialize>(
        &self,
        module: &str,
        id: &str,
        detail: &T,
    ) -> ApiResult<()> {
        let detail = bson::to_bson(detail).map_err(|e| ApiError::internal(&e))?;
        self.r
            .coll(module)
            .update_one(
                doc! { "_id": id, "orgId": self.org },
                doc! { "$set": { "detail": detail } },
            )
            .await?;
        Ok(())
    }

    /// The next number of a series (`BK-SKY`), from 1.
    pub async fn next(&self, series: &str) -> ApiResult<i64> {
        let id = format!("{}/{series}", self.org);
        let counted = self
            .r
            .db
            .collection::<Document>(COUNTERS)
            .find_one_and_update(doc! { "_id": id }, doc! { "$inc": { "n": 1_i64 } })
            .upsert(true)
            .return_document(ReturnDocument::After)
            .await?;
        Ok(counted.and_then(|d| d.get_i64("n").ok()).unwrap_or(1))
    }

    /// `BK-SKY-0007`.
    pub async fn number(&self, prefix: &str, code: &str) -> ApiResult<String> {
        let series = if code.is_empty() {
            prefix.to_owned()
        } else {
            format!("{prefix}-{code}")
        };
        Ok(format!("{series}-{:04}", self.next(&series).await?))
    }

    /// Asks Communications to send an email. Nothing is sent to nobody.
    pub async fn notify(&self, letter: &Letter) -> ApiResult<()> {
        if letter.to.is_empty() {
            return Ok(());
        }
        let mut v = values(json!({
            "subject": letter.subject, "email": letter.to, "kind": letter.kind,
            "body": letter.html(), "status": "queued",
        }));
        if !letter.booking.is_empty() {
            v.insert("booking".into(), json!(letter.booking));
        }
        self.create(crate::NOTICES, v).await.map(|_| ())
    }
}

/// An email: whom it greets, its lines, a table of facts, and what it is about.
#[derive(Debug, Default)]
pub struct Letter {
    pub to: String,
    pub kind: &'static str,
    pub subject: String,
    pub name: String,
    pub lines: Vec<String>,
    pub rows: Vec<(String, String)>,
    pub booking: String,
    pub from: String,
}

impl Letter {
    pub fn new(to: &str, kind: &'static str, subject: impl Into<String>) -> Self {
        Self {
            to: to.to_owned(),
            kind,
            subject: subject.into(),
            ..Self::default()
        }
    }

    pub fn line(mut self, text: impl Into<String>) -> Self {
        self.lines.push(text.into());
        self
    }

    pub fn row(mut self, what: &str, is: impl Into<String>) -> Self {
        let is = is.into();
        if !is.is_empty() {
            self.rows.push((what.to_owned(), is));
        }
        self
    }

    pub fn html(&self) -> String {
        let mut out =
            String::from("<div style=\"font:15px/1.6 Arial,sans-serif;max-width:600px\">");
        let hello = format!("Hello {}", self.name);
        let lines = std::iter::once(hello.trim_end()).chain(self.lines.iter().map(String::as_str));
        for line in lines.filter(|l| !l.is_empty()) {
            let _ = write!(out, "<p>{}</p>", escape(line));
        }
        if !self.rows.is_empty() {
            out += "<table role=\"presentation\" cellpadding=\"4\" style=\"border-collapse:collapse\">";
            for (what, is) in &self.rows {
                let _ = write!(
                    out,
                    "<tr valign=\"top\"><td><b>{}</b></td><td>{}</td></tr>",
                    escape(what),
                    escape(is)
                );
            }
            out += "</table>";
        }
        if !self.from.is_empty() {
            let _ = write!(out, "<p>{}</p>", escape(&self.from));
        }
        out + "</div>"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_values_and_counts_money_exactly() {
        let v = values(json!({ "a": "x", "n": 2.6, "y": true, "m": 19.99, "t": ["p", 3] }));
        assert_eq!(
            (v.s("a"), v.s("z"), v.int("n"), v.f("z")),
            ("x", "", 3, 0.0)
        );
        assert!(v.on("y") && !v.on("a"));
        assert_eq!((v.paise("m"), rupees(1999)), (1999, json!(19.99)));
        assert_eq!(v.list("t"), vec!["p".to_owned()]);
        assert_eq!((share(10_000, 12.5), share(333, 50.0)), (1250, 167));
        assert_eq!(money(1_234_567_50, "INR"), "₹12,34,567.50");
        assert_eq!(values(json!(1)).len(), 0);
        assert_eq!(
            iso(ms_of("2027-01-01T10:00:00Z").unwrap() + 400),
            "2027-01-01T10:00:00Z"
        );
        assert_eq!(today().len(), 10);
    }

    #[test]
    fn letters_escape_what_people_typed() {
        let l = Letter::new("a@b.test", "team", "Hi")
            .line("<b>x</b>")
            .row("Unit", "A-101")
            .row("Empty", "");
        let html = l.html();
        assert!(html.contains("&lt;b&gt;x&lt;/b&gt;") && html.contains("A-101"));
        assert_eq!(l.rows.len(), 1);
    }
}
