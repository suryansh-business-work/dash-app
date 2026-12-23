//! What every rule of the laundry stands on: reading record values, time, short codes, numbering, and who asks.

use axum::http::{HeaderMap, StatusCode};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde_json::{Map, Value, json};

pub type Values = Map<String, Value>;

/// Reading a record's plain values: what is missing reads as empty, zero or no.
pub trait Get {
    fn s(&self, key: &str) -> &str;
    fn f(&self, key: &str) -> f64;
    fn yes(&self, key: &str) -> bool;
    fn list(&self, key: &str) -> Vec<String>;
    /// Latitude and longitude, when both are numbers.
    fn place(&self) -> Option<(f64, f64)>;
}

impl Get for Values {
    fn s(&self, key: &str) -> &str {
        self.get(key).and_then(Value::as_str).unwrap_or_default()
    }
    fn f(&self, key: &str) -> f64 {
        self.get(key).and_then(Value::as_f64).unwrap_or(0.0)
    }
    fn yes(&self, key: &str) -> bool {
        self.get(key).and_then(Value::as_bool).unwrap_or(false)
    }
    fn list(&self, key: &str) -> Vec<String> {
        let items = self.get(key).and_then(Value::as_array);
        let texts = items.into_iter().flatten().filter_map(Value::as_str);
        texts.map(str::to_owned).collect()
    }
    fn place(&self) -> Option<(f64, f64)> {
        let n = |k: &str| self.get(k).and_then(Value::as_f64);
        Some((n("lat")?, n("lng")?))
    }
}

impl Get for RecordView {
    fn s(&self, key: &str) -> &str {
        self.values.s(key)
    }
    fn f(&self, key: &str) -> f64 {
        self.values.f(key)
    }
    fn yes(&self, key: &str) -> bool {
        self.values.yes(key)
    }
    fn list(&self, key: &str) -> Vec<String> {
        self.values.list(key)
    }
    fn place(&self) -> Option<(f64, f64)> {
        self.values.place()
    }
}

/// `{ "a": 1 }` as values.
pub fn vals(v: Value) -> Values {
    match v {
        Value::Object(m) => m,
        _ => Values::new(),
    }
}

/// Money rounded to whole paise.
pub fn rupees(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

pub fn now_ms() -> i64 {
    DateTime::now().timestamp_millis()
}

/// An instant as records keep it (whole seconds, UTC).
pub fn stamp(ms: i64) -> String {
    portal_engine::values::stamp(DateTime::from_millis(ms.div_euclid(1000) * 1000))
}

pub fn ms(text: &str) -> Option<i64> {
    DateTime::parse_rfc3339_str(text)
        .ok()
        .map(|d| d.timestamp_millis())
}

/// A time as people type it: RFC 3339, or a plain `2026-12-23 09:30` (`T` or a space, seconds optional) read in
/// the organization's time zone from Admin's settings (UTC while there is none).
pub async fn local_ms(records: &Records, org: &str, text: &str) -> Option<i64> {
    let t = text.trim();
    if let Some(at) = ms(t) {
        return Some(at);
    }
    let plain = t.replacen(' ', "T", 1);
    let ok = (16..=19).contains(&plain.len())
        && plain.is_char_boundary(10)
        && portal_engine::values::is_date(&plain[..10])
        && plain.as_bytes().get(10) == Some(&b'T');
    if !ok {
        return None;
    }
    let set = doc! { "$gt": ["$timeZone", ""] };
    let zone = doc! { "$cond": [set, "$timeZone", "UTC"] };
    let parse =
        doc! { "$dateFromString": { "dateString": &plain, "timezone": zone, "onError": null } };
    let read = |stage: Document| async move {
        let mut rows = records
            .db
            .collection::<Document>(portal_engine::i18n::FORMATS)
            .aggregate([stage, doc! { "$project": { "_id": 0, "at": parse } }])
            .await
            .ok()?;
        rows.advance().await.ok()?.then_some(())?;
        let row: Document = rows.deserialize_current().ok()?;
        row.get_datetime("at").ok().map(|d| d.timestamp_millis())
    };
    if let Some(at) = read(doc! { "$match": { "_id": org } }).await {
        return Some(at);
    }
    ms(&format!(
        "{plain}{}Z",
        if plain.len() == 16 { ":00" } else { "" }
    ))
}

/// Letters and digits that are not mixed up when read from a tag or said on the phone.
const PLAIN: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// `n` random letters and digits from [`PLAIN`].
pub fn random_code(n: usize) -> String {
    let mut out = String::with_capacity(n);
    while out.len() < n {
        for byte in uuid::Uuid::new_v4().as_bytes().iter().skip(9) {
            if out.len() < n {
                out.push(char::from(PLAIN[usize::from(*byte) % PLAIN.len()]));
            }
        }
    }
    out
}

pub fn invalid(field: &str, message: impl Into<String>) -> ApiError {
    ApiError::invalid([(field.to_owned(), message.into())].into())
}

pub fn conflict(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, message)
}

pub fn missing(what: &str) -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, format!("{what} was not found."))
}

pub fn refused(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, message)
}

/// The next number of a series (orders of a branch, batches, transfers), one after the other per organization.
pub async fn next_in(records: &Records, org: &str, series: &str) -> ApiResult<i64> {
    let counter = records
        .db
        .collection::<Document>("_laundry_numbers")
        .find_one_and_update(
            doc! { "_id": format!("{org}:{series}") },
            doc! { "$inc": { "n": 1_i64 } },
        )
        .upsert(true)
        .return_document(ReturnDocument::After)
        .await?;
    Ok(counter.and_then(|d| d.get_i64("n").ok()).unwrap_or(1))
}

/// A record that must exist in the organization and not be deleted.
pub async fn must(records: &Records, org: &str, module: &str, id: &str) -> ApiResult<RecordView> {
    match records.get(org, module, id).await? {
        Some(r) if r.deleted_at.is_none() => Ok(r),
        _ => Err(missing(&format!("The {}", singular(module)))),
    }
}

fn singular(module: &str) -> &str {
    match module {
        "items" => "garment",
        "orders" => "order",
        "batches" => "batch",
        "machines" => "machine",
        "trips" => "trip",
        "transfers" => "transfer",
        "issues" => "issue",
        "customers" => "customer",
        "subscriptions" => "subscription",
        "plans" => "package",
        "wages" => "wage sheet",
        "branches" => "branch",
        "services" => "service",
        "garments" => "garment type",
        _ => "record",
    }
}

/// Changes some values of a record, keeping the rest; a change made meanwhile by someone else is read again and
/// the same change applied to it.
pub async fn patch(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    changes: &Values,
    who: &Actor,
) -> ApiResult<RecordView> {
    for _ in 0..8 {
        let now = must(records, org, module, id).await?;
        let mut values = now.values.clone();
        values.extend(changes.clone());
        match records
            .update(org, module, id, &values, now.version, who)
            .await?
        {
            Outcome::Done(r) => return Ok(r),
            Outcome::NotFound => return Err(missing("The record")),
            Outcome::Conflict(_) => {}
        }
    }
    Err(conflict("The record kept changing; try again."))
}

/// Records of a module whose values match, as stored (no references filled).
pub async fn find(
    records: &Records,
    org: &str,
    module: &str,
    matching: Value,
) -> ApiResult<Vec<RecordView>> {
    records.all(org, module, &vals(matching)).await
}

/// Who asks from the team, and whether they run the organization.
pub struct Desk {
    pub who: Actor,
    pub email: String,
    pub boss: bool,
}

impl Desk {
    pub async fn of(st: &AppState, h: &HeaderMap, org: &str) -> ApiResult<Self> {
        let (user, access) = st.org(h, org).await?;
        Ok(Self {
            who: Actor::person(&user.email),
            email: user.email.clone(),
            boss: !limited(&user, &access),
        })
    }

    /// Only owners and admins may.
    pub fn boss(&self, what: &str) -> ApiResult<()> {
        if self.boss {
            Ok(())
        } else {
            Err(refused(format!("Only owners and admins may {what}.")))
        }
    }
}

/// `{ items, total }` of record answers.
pub fn listing(items: &[RecordView]) -> Value {
    let all: Vec<Value> = items.iter().map(RecordView::json).collect();
    json!({ "items": all, "total": items.len() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_use_plain_letters() {
        let c = random_code(12);
        assert_eq!(c.len(), 12);
        assert!(c.bytes().all(|b| PLAIN.contains(&b)));
        assert_ne!(random_code(12), c);
    }

    #[test]
    fn values_read_plainly() {
        let v = vals(json!({ "a": "x", "n": 2.5, "on": true, "l": ["p", 3] }));
        assert_eq!((v.s("a"), v.s("none")), ("x", ""));
        assert!((v.f("n") - 2.5).abs() < f64::EPSILON && v.f("a") == 0.0);
        assert!(v.yes("on") && !v.yes("n"));
        assert_eq!(v.list("l"), vec!["p".to_owned()]);
        assert!(vals(json!(3)).is_empty());
        assert!((rupees(10.005_1) - 10.01).abs() < 1e-9);
        assert_eq!(ms(&stamp(1_700_000_000_123)), Some(1_700_000_000_000));
        assert_eq!(singular("orders"), "order");
        assert_eq!(singular("x"), "record");
    }
}
