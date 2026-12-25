//! The ground every rule of this portal stands on: which organization, who acts, how records are read, and how several
//! of them change together or not at all.
//!
//! A record keeps the engine's shape and may carry a `detail` document beside its `values` for what is not a plain
//! field: the guests of a booking, the rules it was made under. The engine leaves `detail` alone and no event holds it.
//!
//! [`change!`] runs a body in one transaction and runs it again when it met another change. That is how the last place
//! is never given away twice: every booking first writes the guard of what it wants ([`Tx::lock`]), so two that want
//! the same thing meet, and the second one looks again at what the first one left.

use futures::TryStreamExt;
use mongodb::bson::{self, Bson, DateTime, Document, doc};
use mongodb::error::Error;
use mongodb::{ClientSession, Collection};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{Actor, RecordView, Records, module_of};
use portal_engine::values::normalize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::time::Duration;

pub type Values = Map<String, Value>;

pub const MINUTE: i64 = 60_000;
pub const HOUR: i64 = 60 * MINUTE;
pub const DAY: i64 = 24 * HOUR;
/// Who does what a visitor does on the booking page, and what happens by itself.
pub const VISITOR: &str = "visitor@bookings";
pub const CLOCK: &str = "clock@bookings";

const GUARDS: &str = "_guards";
/// How often a change that met another one is run again.
const ROUNDS: u32 = 40;

/// Reading plain values: what is missing is empty, zero or no.
pub trait Read {
    fn s(&self, key: &str) -> &str;
    fn n(&self, key: &str) -> i64;
    fn on(&self, key: &str) -> bool;
    /// Money in whole hundredths, so that sums are exact.
    fn cents(&self, key: &str) -> i64;
    /// A moment in milliseconds, 0 when there is none.
    fn at(&self, key: &str) -> i64;
}

impl Read for Values {
    fn s(&self, key: &str) -> &str {
        self.get(key).and_then(Value::as_str).unwrap_or_default()
    }
    fn n(&self, key: &str) -> i64 {
        whole(self.get(key), 1.0)
    }
    fn on(&self, key: &str) -> bool {
        self.get(key) == Some(&Value::Bool(true))
    }
    fn cents(&self, key: &str) -> i64 {
        whole(self.get(key), 100.0)
    }
    fn at(&self, key: &str) -> i64 {
        ms_of(self.s(key)).unwrap_or(0)
    }
}

#[allow(clippy::cast_possible_truncation)]
fn whole(v: Option<&Value>, times: f64) -> i64 {
    (v.and_then(Value::as_f64).unwrap_or(0.0) * times).round() as i64
}

/// Hundredths as the amount a currency field holds.
#[allow(clippy::cast_precision_loss)]
pub fn amount(cents: i64) -> Value {
    json!(cents as f64 / 100.0)
}

/// The hundredths of an amount.
#[allow(clippy::cast_possible_truncation)]
pub fn cents_of(amount: f64) -> i64 {
    (amount * 100.0).round() as i64
}

pub fn now() -> i64 {
    DateTime::now().timestamp_millis()
}
/// A moment as records keep it, in whole seconds, so that such texts sort by time.
pub fn iso(ms: i64) -> String {
    let at = DateTime::from_millis(ms.div_euclid(1000) * 1000);
    at.try_to_rfc3339_string().unwrap_or_default()
}
pub fn ms_of(text: &str) -> Option<i64> {
    let at = DateTime::parse_rfc3339_str(text).ok()?;
    Some(at.timestamp_millis())
}
pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Letters and digits nobody mixes up when they are read aloud or typed from paper.
pub const CLEAR: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// `n` (at most 30) random letters and digits.
pub fn code(n: usize) -> String {
    let (a, b) = (
        uuid::Uuid::new_v4().into_bytes(),
        uuid::Uuid::new_v4().into_bytes(),
    );
    // Bytes 6 and 8 of a random id hold its version, so they are left out.
    let random = a.iter().chain(&b).enumerate();
    random
        .filter(|(i, _)| !matches!(i % 16, 6 | 8))
        .take(n)
        .map(|(_, byte)| char::from(CLEAR[usize::from(byte % 32)]))
        .collect()
}

pub fn bad(field: &str, message: impl Into<String>) -> ApiError {
    ApiError::invalid([(field.to_owned(), message.into())].into())
}
pub fn taken(message: impl Into<String>) -> ApiError {
    ApiError::new(axum::http::StatusCode::CONFLICT, message)
}
pub fn bson_of<T: Serialize>(v: &T) -> ApiResult<Bson> {
    bson::to_bson(v).map_err(|e| ApiError::internal(&e))
}
pub fn read<T: DeserializeOwned>(d: &Document) -> ApiResult<T> {
    bson::from_document(d.clone()).map_err(|e| ApiError::internal(&e))
}
/// `{ "a": 1 }` as values.
pub fn values(v: Value) -> Values {
    match v {
        Value::Object(m) => m,
        _ => Values::new(),
    }
}
/// Text of at most `max` characters without the spaces around it.
pub fn text(field: &str, given: &str, max: usize) -> ApiResult<String> {
    let t = given.trim();
    if t.chars().count() > max {
        return Err(bad(field, format!("Use at most {max} characters.")));
    }
    Ok(t.to_owned())
}

/// A record as stored.
#[derive(Debug, Clone)]
pub struct Rec {
    pub id: String,
    pub v: Values,
    pub version: i64,
    raw: Document,
}

impl Rec {
    pub fn new(raw: Document) -> Self {
        let view = RecordView::from_doc(&raw);
        Self {
            id: view.id,
            v: view.values,
            version: view.version,
            raw,
        }
    }
    pub fn view(&self) -> RecordView {
        RecordView::from_doc(&self.raw)
    }
    pub fn detail<T: DeserializeOwned + Default>(&self) -> ApiResult<T> {
        match self.raw.get_document("detail") {
            Ok(d) => read(d),
            Err(_) => Ok(T::default()),
        }
    }
    pub fn made_at(&self) -> i64 {
        let at = self.raw.get_datetime("createdAt");
        at.map_or(0, |d| d.timestamp_millis())
    }
}

/// Which organization, and who acts.
#[derive(Clone, Copy)]
pub struct Cx<'a> {
    pub r: &'a Records,
    pub org: &'a str,
    pub who: &'a Actor,
}

impl Cx<'_> {
    pub fn coll(&self, name: &str) -> Collection<Document> {
        self.r.db.collection(name)
    }

    /// Live records of a module that match, at most 5000.
    pub async fn find(
        &self,
        module: &str,
        matching: Document,
        sort: Document,
    ) -> ApiResult<Vec<Rec>> {
        let filter = live(self.org, matching);
        let coll = self.coll(module);
        let found = coll.find(filter).sort(sort).limit(5000);
        let docs: Vec<Document> = found.await?.try_collect().await?;
        Ok(docs.into_iter().map(Rec::new).collect())
    }

    pub async fn get(&self, module: &str, id: &str) -> ApiResult<Rec> {
        let coll = self.coll(module);
        let d = coll.find_one(live(self.org, doc! { "_id": id })).await?;
        d.map(Rec::new).ok_or_else(|| self.missing(module))
    }

    fn missing(&self, module: &str) -> ApiError {
        let one = self.r.module(module).map(|m| m.singular.to_lowercase());
        ApiError::not_found(format!("No such {}.", one.unwrap_or_default()))
    }
}

fn live(org: &str, matching: Document) -> Document {
    let mut filter = doc! { "orgId": org, "deletedAt": Bson::Null };
    filter.extend(matching);
    filter
}

/// Several changes that are saved together.
pub struct Tx<'a> {
    pub cx: Cx<'a>,
    session: Option<ClientSession>,
    met: bool,
}

/// Runs an action inside the transaction when there is one, and notes when it met another change.
macro_rules! act {
    ($tx:expr, $action:expr) => {{
        let action = $action;
        let done = if let Some(s) = $tx.session.as_mut() {
            action.session(s).await
        } else {
            action.await
        };
        done.map_err(|e| $tx.trouble(&e))
    }};
}

/// `change!(cx, |tx| body)`: the body (an `ApiResult`) in one transaction, run again when it met another change.
#[macro_export]
macro_rules! change {
    ($cx:expr, |$tx:ident| $body:expr) => {{
        let mut round = 0;
        loop {
            let mut held = $crate::cx::Tx::open($cx).await?;
            let out = {
                let $tx = &mut held;
                async { $body }.await
            };
            if let Some(done) = held.close(out, &mut round).await {
                break done;
            }
        }
    }};
}

impl<'a> Tx<'a> {
    pub async fn open(cx: Cx<'a>) -> ApiResult<Self> {
        let mut session = None;
        if cx.r.transactions {
            let mut s = cx.r.client.start_session().await?;
            s.start_transaction().await?;
            session = Some(s);
        }
        Ok(Self {
            cx,
            session,
            met: false,
        })
    }

    fn trouble(&mut self, e: &Error) -> ApiError {
        let twice = e.to_string().contains("E11000");
        self.met = twice || e.contains_label(mongodb::error::TRANSIENT_TRANSACTION_ERROR);
        if self.met {
            taken("Someone else changed this at the same moment. Try again.")
        } else {
            ApiError::internal(e)
        }
    }

    /// Saves everything after `Ok`, nothing after `Err`. `None`: it met another change and has to run again.
    pub async fn close<T>(mut self, out: ApiResult<T>, round: &mut u32) -> Option<ApiResult<T>> {
        let Some(mut s) = self.session.take() else {
            self.cx.r.outbox_ready.notify_one();
            return Some(out);
        };
        let mut met = self.met && out.is_err();
        let mut out = out;
        if out.is_err() {
            let _ = s.abort_transaction().await;
        } else {
            let mut saved = s.commit_transaction().await;
            for _ in 0..3 {
                match &saved {
                    Err(e)
                        if e.contains_label(mongodb::error::UNKNOWN_TRANSACTION_COMMIT_RESULT) =>
                    {
                        saved = s.commit_transaction().await;
                    }
                    _ => break,
                }
            }
            if let Err(e) = saved {
                met = e.contains_label(mongodb::error::TRANSIENT_TRANSACTION_ERROR);
                out = Err(self.trouble(&e));
            } else {
                self.cx.r.outbox_ready.notify_one();
            }
        }
        if !met || *round >= ROUNDS {
            return Some(out);
        }
        *round += 1;
        // Not all at the same moment again.
        let spread = u64::from(uuid::Uuid::new_v4().into_bytes()[0]) / 8;
        tokio::time::sleep(Duration::from_millis(u64::from(*round) * 5 + spread)).await;
        None
    }

    /// Takes the guards of these things in one order for everyone, so nobody waits for anybody in a circle.
    pub async fn lock(&mut self, things: &[String]) -> ApiResult<()> {
        let mut things = things.to_vec();
        things.sort();
        things.dedup();
        for thing in things {
            let id = format!("{}/{thing}", self.cx.org);
            self.set(
                GUARDS,
                doc! { "_id": id },
                doc! { "$inc": { "rev": 1_i64 } },
                true,
            )
            .await?;
        }
        Ok(())
    }

    pub async fn one(&mut self, coll: &str, filter: Document) -> ApiResult<Option<Document>> {
        let coll = self.cx.coll(coll);
        act!(self, coll.find_one(filter))
    }

    pub async fn many(
        &mut self,
        coll: &str,
        filter: Document,
        sort: Document,
    ) -> ApiResult<Vec<Document>> {
        let coll = self.cx.coll(coll);
        let found = coll.find(filter).sort(sort).limit(5000);
        let docs = if let Some(s) = self.session.as_mut() {
            match found.session(&mut *s).await {
                Ok(mut cursor) => cursor.stream(s).try_collect().await,
                Err(e) => Err(e),
            }
        } else {
            match found.await {
                Ok(cursor) => cursor.try_collect().await,
                Err(e) => Err(e),
            }
        };
        docs.map_err(|e| self.trouble(&e))
    }

    /// Live records of a module that match.
    pub async fn recs(
        &mut self,
        module: &str,
        matching: Document,
        sort: Document,
    ) -> ApiResult<Vec<Rec>> {
        let docs = self.many(module, live(self.cx.org, matching), sort).await?;
        Ok(docs.into_iter().map(Rec::new).collect())
    }

    pub async fn rec(&mut self, module: &str, id: &str) -> ApiResult<Rec> {
        let d = self
            .one(module, live(self.cx.org, doc! { "_id": id }))
            .await?;
        d.map(Rec::new).ok_or_else(|| self.cx.missing(module))
    }

    /// Adds a document to one of this portal's own collections.
    pub async fn add(&mut self, coll: &str, d: Document) -> ApiResult<()> {
        let coll = self.cx.coll(coll);
        act!(self, coll.insert_one(&d)).map(|_| ())
    }

    /// Changes the first document that matches (or makes it, with `make`); whether there was one.
    pub async fn set(
        &mut self,
        coll: &str,
        filter: Document,
        to: Document,
        make: bool,
    ) -> ApiResult<bool> {
        let coll = self.cx.coll(coll);
        let done = act!(self, coll.update_one(filter, to).upsert(make))?;
        Ok(done.matched_count > 0)
    }

    pub async fn drop_all(&mut self, coll: &str, filter: Document) -> ApiResult<()> {
        let coll = self.cx.coll(coll);
        act!(self, coll.delete_many(filter)).map(|_| ())
    }

    fn checked(&self, module: &str, v: &Values) -> ApiResult<(Values, Bson)> {
        let def = self.cx.r.def_for(self.cx.org);
        let v = normalize(module_of(&def, module)?, v).map_err(ApiError::invalid)?;
        let stored = bson_of(&v)?;
        Ok((v, stored))
    }

    /// Writes a new record and tells about it.
    pub async fn new_rec<D: Serialize>(
        &mut self,
        module: &str,
        v: &Values,
        detail: &D,
    ) -> ApiResult<Rec> {
        let rec = self.quiet_rec(module, v, detail).await?;
        let keys = rec.v.iter().filter(|(_, x)| !x.is_null());
        let keys: Vec<&String> = keys.map(|(k, _)| k).collect();
        // What only this portal may read stays here.
        let shown = self.cx.r.shareable(module, &rec.v);
        self.tell(module, "created", &rec, &shown, &keys).await?;
        Ok(rec)
    }

    /// Writes a new record without a word to the other portals.
    pub async fn quiet_rec<D: Serialize>(
        &mut self,
        module: &str,
        v: &Values,
        detail: &D,
    ) -> ApiResult<Rec> {
        let (_, stored) = self.checked(module, v)?;
        let (at, by) = (DateTime::now(), &self.cx.who.email);
        let raw = doc! {
            "_id": new_id(), "orgId": self.cx.org, "values": stored, "detail": bson_of(detail)?,
            "version": 1_i64, "createdAt": at, "createdBy": by, "updatedAt": at, "updatedBy": by,
            "deletedAt": Bson::Null, "source": Bson::Null,
        };
        self.add(module, raw.clone()).await?;
        Ok(Rec::new(raw))
    }

    /// Saves `rec` as it is now in memory, with a new `detail` when one is given, and tells what changed.
    pub async fn save<D: Serialize>(
        &mut self,
        module: &str,
        rec: &Rec,
        detail: Option<&D>,
    ) -> ApiResult<Rec> {
        let (v, stored) = self.checked(module, &rec.v)?;
        let before = rec.view().values;
        let changed: Vec<&String> = v
            .iter()
            .filter(|(k, x)| before.get(*k).unwrap_or(&Value::Null) != *x)
            .map(|(k, _)| k)
            .collect();
        let mut set = doc! {
            "values": stored, "updatedAt": DateTime::now(), "updatedBy": &self.cx.who.email, "version": rec.version + 1,
        };
        if let Some(d) = detail {
            set.insert("detail", bson_of(d)?);
        }
        let mine = doc! { "_id": &rec.id, "orgId": self.cx.org, "version": rec.version };
        if !self
            .set(module, mine, doc! { "$set": set.clone() }, false)
            .await?
        {
            self.met = true;
            return Err(taken(
                "Someone else changed this at the same moment. Try again.",
            ));
        }
        let mut raw = rec.raw.clone();
        raw.extend(set);
        let after = Rec::new(raw);
        if !changed.is_empty() {
            let shown = self.cx.r.shareable(module, &after.v);
            self.tell(module, "updated", &after, &shown, &changed)
                .await?;
        }
        Ok(after)
    }

    /// Queues `bookings.<module>.<what>` with `v` as the record's values.
    pub async fn tell(
        &mut self,
        module: &str,
        what: &str,
        rec: &Rec,
        v: &Values,
        changed: &[&String],
    ) -> ApiResult<()> {
        let def = self.cx.r.module(module)?;
        let title = v.s(&def.title_field);
        let data = json!({ "id": rec.id, "title": title, "values": v, "changed": changed, "source": null });
        self.say(&format!("{module}.{what}"), data).await
    }

    /// Queues `bookings.<what>` as it is.
    pub async fn say(&mut self, what: &str, data: Value) -> ApiResult<()> {
        if !self.cx.r.events {
            return Ok(());
        }
        let portal = &self.cx.r.def.id;
        let (kind, by) = (format!("{portal}.{what}"), self.cx.who);
        let event = Envelope::new(&kind, portal, self.cx.org, &by.email, by.hops, data);
        self.add(OUTBOX, event.outbox_doc()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_values_whatever_is_missing() {
        let v = values(
            json!({ "a": "x", "n": 3.0, "y": true, "m": 19.99, "t": "2027-01-01T10:00:00Z" }),
        );
        assert_eq!((v.s("a"), v.s("z"), v.n("n"), v.n("z")), ("x", "", 3, 0));
        assert!(v.on("y") && !v.on("a"));
        assert_eq!((v.cents("m"), amount(1999)), (1999, json!(19.99)));
        assert_eq!(iso(v.at("t") + 120), "2027-01-01T10:00:00Z");
        assert_eq!((v.at("a"), values(json!(1)).len()), (0, 0));
    }

    #[test]
    fn codes_are_clear_and_never_the_same() {
        let c = code(16);
        assert!(
            c.len() == 16 && c.bytes().all(|b| CLEAR.contains(&b)),
            "{c}"
        );
        assert_ne!(c, code(16));
        assert_eq!(text("a", " b ", 1).unwrap(), "b");
        assert_eq!(text("a", "bcd", 2).unwrap_err().status, 422);
    }
}
