//! What the rules of a vertical portal (laundry, salon) stand on: reading record values, time, short codes, numbering,
//! and who asks. Use `crate::kit::*`; do not copy it into a portal.

use crate::error::{ApiError, ApiResult};
use crate::http::{AppState, limited};
use crate::records::{Actor, Outcome, RecordView, Records};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{MethodRouter, get};
use mongodb::bson::{self, DateTime, Document, doc};
use mongodb::options::ReturnDocument;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::future::Future;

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
    crate::values::stamp(DateTime::from_millis(ms.div_euclid(1000) * 1000))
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
        && crate::values::is_date(&plain[..10])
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
            .collection::<Document>(crate::i18n::FORMATS)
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
        .collection::<Document>(&format!("_{}_numbers", records.def.id))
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
        _ => {
            let word = records.module(module)?.singular.to_lowercase();
            Err(missing(&format!("The {word}")))
        }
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

/// Makes the indexes a portal's own rules ask for: a collection, and a key next to the organization.
pub async fn indexes(records: &Records, all: &[(&str, &str)]) -> Result<(), String> {
    for (coll, key) in all {
        let keys = doc! { "orgId": 1, *key: 1 };
        let index = mongodb::IndexModel::builder().keys(keys).build();
        let coll = records.db.collection::<Document>(coll);
        coll.create_index(index).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Whether the numbers of a record that is being written make sense: `(field, least, most)`. An empty one is fine.
pub fn within(values: &Values, limits: &[(&str, f64, f64)]) -> ApiResult<()> {
    for (key, least, most) in limits {
        let there = values.get(*key).is_some_and(|v| !v.is_null());
        if there && !(*least..=*most).contains(&values.f(key)) {
            return Err(invalid(key, format!("Use {least} to {most}.")));
        }
    }
    Ok(())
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

/// The organization's clock at an instant, `YYYY-MM-DD HH:MM`: in the time zone of Admin's settings (UTC while there is
/// none). Its first ten characters are the day.
pub async fn local_text(records: &Records, org: &str, at: i64) -> String {
    let set = doc! { "$gt": ["$timeZone", ""] };
    let zone = doc! { "$cond": [set, "$timeZone", "UTC"] };
    let text = doc! { "$dateToString": { "date": DateTime::from_millis(at), "format": "%Y-%m-%d %H:%M", "timezone": zone } };
    let read = async {
        let mut rows = records
            .db
            .collection::<Document>(crate::i18n::FORMATS)
            .aggregate([
                doc! { "$match": { "_id": org } },
                doc! { "$project": { "_id": 0, "text": text } },
            ])
            .await
            .ok()?;
        rows.advance().await.ok()?.then_some(())?;
        let row: Document = rows.deserialize_current().ok()?;
        row.get_str("text").ok().map(str::to_owned)
    };
    read.await
        .unwrap_or_else(|| stamp(at)[..16].replacen('T', " ", 1))
}

/// How long a lock lives when its holder never gives it back (the server stopped).
const LOCK_MS: i64 = 30_000;

/// Runs `work` while nobody else in the organization runs work under the same `key`: two people booking the same hour,
/// two tills using the last session of a package. Waits up to five seconds. Never lock inside a lock of the same key.
pub async fn locked<T>(
    records: &Records,
    org: &str,
    key: &str,
    work: impl Future<Output = ApiResult<T>>,
) -> ApiResult<T> {
    let locks = records
        .db
        .collection::<Document>(&format!("_{}_locks", records.def.id));
    let id = format!("{org}:{key}");
    let token = uuid::Uuid::new_v4().to_string();
    let mut held = false;
    for _ in 0..125 {
        let row = doc! { "_id": &id, "by": &token, "until": now_ms() + LOCK_MS };
        match locks.insert_one(row).await {
            Ok(_) => {
                held = true;
                break;
            }
            Err(e) if crate::tenancy::is_duplicate(&e) => {
                locks
                    .delete_one(doc! { "_id": &id, "until": { "$lt": now_ms() } })
                    .await?;
                tokio::time::sleep(std::time::Duration::from_millis(40)).await;
            }
            Err(e) => return Err(e.into()),
        }
    }
    if !held {
        return Err(conflict("Someone else is changing this. Try again."));
    }
    let done = work.await;
    locks.delete_one(doc! { "_id": &id, "by": &token }).await?;
    done
}

/// The rules an organization saved in `coll`, or the defaults.
pub async fn load_rules<T: DeserializeOwned + Default>(
    records: &Records,
    org: &str,
    coll: &str,
) -> ApiResult<T> {
    let rules = records.db.collection::<Document>(coll);
    let Some(mut d) = rules.find_one(doc! { "_id": org }).await? else {
        return Ok(T::default());
    };
    d.remove("_id");
    Ok(bson::from_document(d).unwrap_or_default())
}

pub async fn save_rules<T: Serialize>(
    records: &Records,
    org: &str,
    coll: &str,
    rules: &T,
) -> ApiResult<()> {
    let d = bson::to_document(rules).map_err(|e| ApiError::internal(&e))?;
    records
        .db
        .collection::<Document>(coll)
        .replace_one(doc! { "_id": org }, d)
        .upsert(true)
        .await?;
    Ok(())
}

/// The rules an organization sets for a portal: one document of `COLL` for each.
pub trait Rules: Serialize + DeserializeOwned + Default + Send + Sync + 'static {
    const COLL: &'static str;
    fn check(&self) -> ApiResult<()>;
    /// Who saved them, and when.
    fn sign(&mut self, at: String, by: String);
}

pub async fn rules_of<T: Rules>(records: &Records, org: &str) -> ApiResult<T> {
    load_rules(records, org, T::COLL).await
}

pub async fn set_rules<T: Rules>(
    records: &Records,
    org: &str,
    mut rules: T,
    by: &str,
) -> ApiResult<T> {
    rules.check()?;
    rules.sign(stamp(now_ms()), by.to_owned());
    save_rules(records, org, T::COLL, &rules).await?;
    Ok(rules)
}

/// The route of the rules: members read them, owners and admins save them.
pub fn rules_route<T: Rules>() -> MethodRouter<AppState> {
    let read = async |State(st): State<AppState>, h: HeaderMap, Path(org): Path<String>| {
        Desk::of(&st, &h, &org).await?;
        rules_of::<T>(&st.records, &org).await.map(Json)
    };
    let save = async |State(st): State<AppState>,
                      h: HeaderMap,
                      Path(org): Path<String>,
                      Json(rules): Json<T>| {
        let d = Desk::of(&st, &h, &org).await?;
        d.boss("change the rules")?;
        set_rules(&st.records, &org, rules, &d.email)
            .await
            .map(Json)
    };
    get(read).put(save)
}

/// The record of `module` with this phone, however the number was typed: the last ten digits count.
pub async fn by_phone(
    records: &Records,
    org: &str,
    module: &str,
    phone: &str,
) -> ApiResult<Option<RecordView>> {
    let digits: Vec<String> = phone
        .chars()
        .filter(char::is_ascii_digit)
        .map(String::from)
        .collect();
    if digits.len() < 7 {
        return Ok(None);
    }
    let tail = digits[digits.len().saturating_sub(10)..].join("[^0-9]*");
    let same = doc! { "orgId": org, "deletedAt": null, "values.phone": { "$regex": format!("{tail}[^0-9]*$") } };
    let found = records
        .db
        .collection::<Document>(module)
        .find_one(same)
        .sort(doc! { "createdAt": 1 })
        .await?;
    Ok(found.as_ref().map(RecordView::from_doc))
}

/// Where a customer hears from the organization: WhatsApp when they have a phone and want it, else email.
pub fn reach(customer: &Values) -> Option<(&'static str, String)> {
    let phone = customer.s("phone");
    let wants = customer.get("whatsapp") != Some(&Value::Bool(false));
    if !phone.is_empty() && wants {
        return Some(("whatsapp", phone.to_owned()));
    }
    let email = customer.s("email");
    (!email.is_empty()).then(|| ("email", email.to_owned()))
}

/// Queues a message in the portal's `notices` module; Communications sends it (`<portal>.notices.created`). `more` holds
/// further fields of the module, such as the order it is about.
pub async fn notice(
    records: &Records,
    org: &str,
    to: (&str, &str),
    kind: &str,
    text: (&str, &str),
    more: Value,
) -> ApiResult<()> {
    let key = if to.0 == "email" { "email" } else { "phone" };
    let mut v = vals(json!({
        "subject": text.0, key: to.1, "channel": to.0, "kind": kind, "body": text.1, "status": "queued",
    }));
    v.extend(vals(more));
    let who = Actor::person(&format!("system@{}", records.def.id));
    records.create(org, "notices", &v, None, &who).await?;
    Ok(())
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
    }
}
