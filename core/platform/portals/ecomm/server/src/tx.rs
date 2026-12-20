//! One change of the shop: several records, their stock and their events, saved together or not at all.
//!
//! Records keep the shape the engine gives them (`values`, `version`, `deletedAt`, …) with a `detail` document beside
//! `values` for what is not a plain field: a product's variants, an order's lines. The engine leaves it alone.
//!
//! A change that meets another one (two orders for the same piece, one number taken twice) is thrown away and run
//! again on what the other one left: [`in_tx!`]. Without a replica set (local development only) changes are saved one
//! by one and are not run again.

use crate::util::{Values, conflict, new_id};
use futures::TryStreamExt;
use mongodb::bson::{self, Bson, DateTime, Document, doc};
use mongodb::error::{Error, ErrorKind, WriteFailure};
use mongodb::{ClientSession, Collection};
use portal_engine::def::FieldType;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{Actor, RecordView, Records};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::time::Duration;

/// How often a change that met another one is run again.
pub const TRIES: u32 = 20;
const COUNTERS: &str = "_shop_counters";

/// A record as stored: what the engine shows of it and its `detail`.
#[derive(Debug, Clone)]
pub struct Stored {
    pub view: RecordView,
    doc: Document,
}

impl Stored {
    pub fn new(doc: Document) -> Self {
        Self {
            view: RecordView::from_doc(&doc),
            doc,
        }
    }
    pub fn id(&self) -> &str {
        &self.view.id
    }
    pub fn values(&self) -> &Values {
        &self.view.values
    }
    pub fn detail<T: DeserializeOwned + Default>(&self) -> ApiResult<T> {
        match self.doc.get_document("detail") {
            Ok(d) => bson::from_document(d.clone()).map_err(|e| ApiError::internal(&e)),
            Err(_) => Ok(T::default()),
        }
    }
    fn rev(&self) -> Bson {
        self.doc.get("rev").cloned().unwrap_or(Bson::Null)
    }
}

/// How a record is saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Save {
    /// Someone changed it: a new version and an event.
    Change,
    /// The shop kept a figure of it up to date (stock, points, totals): no new version, so whoever has it open can
    /// still save, and no event.
    Figure,
    /// A figure others want to hear about (a product ran out): an event, no new version.
    Told,
    /// Someone changed it while nobody else knows it yet: a new version, no event.
    Quiet,
    /// From now on others know it: a new version, and the event of something new.
    Shown,
}

/// What became of one run.
pub enum Run<T> {
    Done(ApiResult<T>),
    Again,
}

pub struct Tx<'a> {
    pub records: &'a Records,
    pub org: &'a str,
    pub actor: &'a Actor,
    session: Option<ClientSession>,
    met: bool,
}

/// Runs a [`Tx::find_one`]-like action in the session when there is one.
macro_rules! run {
    ($tx:expr, $action:expr) => {{
        let res = match $tx.session.as_mut() {
            Some(s) => $action.session(s).await,
            None => $action.await,
        };
        match res {
            Ok(v) => Ok(v),
            Err(e) => Err($tx.failed(&e)),
        }
    }};
}

/// `in_tx!(records, org, actor, |tx| body)`: runs `body` (an `ApiResult`) in one transaction, again when it met
/// another change.
#[macro_export]
macro_rules! in_tx {
    ($records:expr, $org:expr, $actor:expr, |$tx:ident| $body:expr) => {{
        let mut tries = 0;
        loop {
            let mut tx = $crate::tx::Tx::begin($records, $org, $actor).await?;
            let $tx = &mut tx;
            let out = async { $body }.await;
            match tx.finish(out).await {
                $crate::tx::Run::Done(done) => break done,
                $crate::tx::Run::Again if tries < $crate::tx::TRIES => {
                    tries += 1;
                    $crate::tx::pause(tries).await;
                }
                $crate::tx::Run::Again => {
                    break Err($crate::util::conflict(
                        "The shop is busy with this record. Try again in a moment.",
                    ));
                }
            }
        }
    }};
}

/// Waits a little longer each time, and not exactly as long as the others who wait.
pub async fn pause(tries: u32) {
    let spread = u64::from(DateTime::now().timestamp_millis().unsigned_abs() as u8 % 16);
    tokio::time::sleep(Duration::from_millis(u64::from(tries.min(10)) * 8 + spread)).await;
}

fn duplicate(e: &Error) -> bool {
    match e.kind.as_ref() {
        ErrorKind::Write(WriteFailure::WriteError(w)) => w.code == 11000,
        ErrorKind::Command(c) => c.code == 11000,
        _ => false,
    }
}

impl<'a> Tx<'a> {
    pub async fn begin(records: &'a Records, org: &'a str, actor: &'a Actor) -> ApiResult<Self> {
        let session = if records.transactions {
            let mut s = records.client.start_session().await?;
            s.start_transaction().await?;
            Some(s)
        } else {
            None
        };
        Ok(Self {
            records,
            org,
            actor,
            session,
            met: false,
        })
    }

    /// Remembers that a write met another change; the run starts over.
    fn failed(&mut self, e: &Error) -> ApiError {
        if e.contains_label(mongodb::error::TRANSIENT_TRANSACTION_ERROR) || duplicate(e) {
            self.met = true;
            return conflict("Someone else changed this at the same moment. Try again.");
        }
        ApiError::internal(e)
    }

    /// Commits after `Ok`, undoes everything after `Err`.
    pub async fn finish<T>(mut self, out: ApiResult<T>) -> Run<T> {
        let again = self.met && self.session.is_some();
        let Ok(value) = out else {
            if let Some(s) = self.session.as_mut() {
                let _ = s.abort_transaction().await;
            }
            return if again { Run::Again } else { Run::Done(out) };
        };
        if let Some(s) = self.session.as_mut() {
            let mut res = s.commit_transaction().await;
            if let Err(e) = &res
                && e.contains_label(mongodb::error::UNKNOWN_TRANSACTION_COMMIT_RESULT)
            {
                res = s.commit_transaction().await;
            }
            if let Err(e) = res {
                return if e.contains_label(mongodb::error::TRANSIENT_TRANSACTION_ERROR) {
                    Run::Again
                } else {
                    Run::Done(Err(ApiError::internal(&e)))
                };
            }
        }
        if self.records.events {
            self.records.outbox_ready.notify_one();
        }
        Run::Done(Ok(value))
    }

    fn coll(&self, name: &str) -> Collection<Document> {
        self.records.db.collection(name)
    }

    pub async fn find_one(&mut self, coll: &str, filter: Document) -> ApiResult<Option<Document>> {
        let coll = self.coll(coll);
        run!(self, coll.find_one(filter.clone()))
    }

    /// Up to `limit` documents, as the transaction sees them.
    pub async fn find(
        &mut self,
        coll: &str,
        filter: Document,
        sort: Document,
        limit: i64,
    ) -> ApiResult<Vec<Document>> {
        let coll = self.coll(coll);
        let find = coll.find(filter).sort(sort).limit(limit);
        let res = match self.session.as_mut() {
            Some(s) => match find.session(&mut *s).await {
                Ok(mut cursor) => cursor.stream(s).try_collect().await,
                Err(e) => Err(e),
            },
            None => match find.await {
                Ok(cursor) => cursor.try_collect().await,
                Err(e) => Err(e),
            },
        };
        res.map_err(|e| self.failed(&e))
    }

    /// Adds a document to one of the shop's own collections (`_shop_…`), which the engine does not know.
    pub async fn insert(&mut self, coll: &str, document: Document) -> ApiResult<()> {
        let coll = self.coll(coll);
        run!(self, coll.insert_one(&document))?;
        Ok(())
    }

    /// Changes the first document of one of the shop's own collections that matches; false when none does.
    pub async fn update(
        &mut self,
        coll: &str,
        filter: Document,
        change: Document,
    ) -> ApiResult<bool> {
        let coll = self.coll(coll);
        let res = run!(self, coll.update_one(filter.clone(), change.clone()))?;
        Ok(res.matched_count > 0)
    }

    /// Takes every document that matches out of one of the shop's own collections.
    pub async fn remove(&mut self, coll: &str, filter: Document) -> ApiResult<()> {
        let coll = self.coll(coll);
        run!(self, coll.delete_many(filter.clone()))?;
        Ok(())
    }

    /// Tells others about a new record with `values` that differ from what is kept here: an email with a code in it.
    pub async fn announce(
        &mut self,
        module: &str,
        stored: &Stored,
        values: Values,
    ) -> ApiResult<()> {
        let mut view = stored.view.clone();
        view.values = values;
        let changed: Vec<String> = view.values.keys().cloned().collect();
        let event = self.event(module, "created", &view, &changed);
        self.tell(event).await
    }

    /// The live record `id` of `module`, or 404 with `missing`.
    pub async fn live(&mut self, module: &str, id: &str, missing: &str) -> ApiResult<Stored> {
        self.maybe(module, id)
            .await?
            .ok_or_else(|| ApiError::not_found(missing))
    }

    pub async fn maybe(&mut self, module: &str, id: &str) -> ApiResult<Option<Stored>> {
        let filter = doc! { "_id": id, "orgId": self.org, "deletedAt": Bson::Null };
        Ok(self.find_one(module, filter).await?.map(Stored::new))
    }

    /// The live records of `module` that match, newest first.
    pub async fn all(&mut self, module: &str, matching: Document) -> ApiResult<Vec<Stored>> {
        let mut filter = doc! { "orgId": self.org, "deletedAt": Bson::Null };
        filter.extend(matching);
        let docs = self
            .find(module, filter, doc! { "createdAt": -1, "_id": 1 }, 5000)
            .await?;
        Ok(docs.into_iter().map(Stored::new).collect())
    }

    fn event(
        &self,
        module: &str,
        action: &str,
        view: &RecordView,
        changed: &[String],
    ) -> Option<Document> {
        if !self.records.events {
            return None;
        }
        let title = self
            .records
            .module(module)
            .ok()
            .and_then(|m| view.values.get(&m.title_field))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let data = json!({ "id": view.id, "title": title, "values": view.values, "changed": changed, "source": view.source });
        Some(self.envelope(&format!("{module}.{action}"), data))
    }

    fn envelope(&self, kind: &str, data: Value) -> Document {
        let portal = &self.records.def.id;
        let kind = format!("{portal}.{kind}");
        let (by, hops) = (&self.actor.email, self.actor.hops);
        Envelope::new(&kind, portal, self.org, by, hops, data).outbox_doc()
    }

    /// Asks another portal for something, once this change is saved: `ecomm.{what}.created` with the request's `id`,
    /// which its answer names.
    pub async fn ask(&mut self, what: &str, id: &str, values: &Value) -> ApiResult<()> {
        let data =
            json!({ "id": id, "title": "", "values": values, "changed": [], "source": null });
        let event = self
            .records
            .events
            .then(|| self.envelope(&format!("{what}.created"), data));
        self.tell(event).await
    }

    async fn tell(&mut self, event: Option<Document>) -> ApiResult<()> {
        if let Some(e) = event {
            let outbox = self.coll(OUTBOX);
            run!(self, outbox.insert_one(e.clone()))?;
        }
        Ok(())
    }

    /// Writes a new record. `values` are completed by the module's fields; `told` queues its event.
    pub async fn create<D: Serialize>(
        &mut self,
        module: &str,
        values: &Values,
        detail: Option<&D>,
        told: bool,
    ) -> ApiResult<Stored> {
        let values = checked(self.records, self.org, module, values)?;
        let now = DateTime::now();
        let mut record = doc! {
            "_id": new_id(),
            "orgId": self.org,
            "values": to_bson(&values)?,
            "createdAt": now, "updatedAt": now,
            "createdBy": &self.actor.email, "updatedBy": &self.actor.email,
            "version": 1_i64,
            "deletedAt": Bson::Null,
            "source": Bson::Null,
            "rev": 1_i64,
        };
        if let Some(d) = detail {
            record.insert("detail", to_bson(d)?);
        }
        let coll = self.coll(module);
        run!(self, coll.insert_one(&record))?;
        let stored = Stored::new(record);
        if told {
            let changed: Vec<String> = values
                .iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, _)| k.clone())
                .collect();
            let event = self.event(module, "created", &stored.view, &changed);
            self.tell(event).await?;
        }
        Ok(stored)
    }

    /// Saves a record read in this transaction with new `values` and, when given, a new `detail`.
    pub async fn save<D: Serialize>(
        &mut self,
        module: &str,
        before: &Stored,
        values: &Values,
        detail: Option<&D>,
        how: Save,
    ) -> ApiResult<Stored> {
        let values = checked(self.records, self.org, module, values)?;
        let changed: Vec<String> = values
            .iter()
            .filter(|(k, v)| before.values().get(*k).unwrap_or(&Value::Null) != *v)
            .map(|(k, _)| k.clone())
            .collect();
        let rev = before.doc.get_i64("rev").unwrap_or(0) + 1;
        let mut set = doc! { "values": to_bson(&values)?, "rev": rev };
        if let Some(d) = detail {
            set.insert("detail", to_bson(d)?);
        }
        if !matches!(how, Save::Figure | Save::Told) {
            set.insert("updatedAt", DateTime::now());
            set.insert("updatedBy", &self.actor.email);
            set.insert("version", before.view.version + 1);
        }
        self.write(module, before, set.clone()).await?;
        let mut after = before.doc.clone();
        after.extend(set);
        let stored = Stored::new(after);
        if !matches!(how, Save::Figure | Save::Quiet) {
            let (action, changed) = if how == Save::Shown {
                let all = values.iter().filter(|(_, v)| !v.is_null());
                ("created", all.map(|(k, _)| k.clone()).collect())
            } else {
                ("updated", changed)
            };
            let event = self.event(module, action, &stored.view, &changed);
            self.tell(event).await?;
        }
        Ok(stored)
    }

    /// Moves a record to the deleted ones.
    pub async fn delete(&mut self, module: &str, before: &Stored) -> ApiResult<()> {
        let now = DateTime::now();
        let set = doc! { "deletedAt": now, "updatedAt": now, "updatedBy": &self.actor.email, "version": before.view.version + 1 };
        self.write(module, before, set).await?;
        let event = self.event(module, "deleted", &before.view, &[]);
        self.tell(event).await
    }

    async fn write(&mut self, module: &str, before: &Stored, set: Document) -> ApiResult<()> {
        let filter = doc! { "_id": before.id(), "orgId": self.org, "version": before.view.version, "rev": before.rev() };
        let coll = self.coll(module);
        let res = run!(
            self,
            coll.update_one(filter.clone(), doc! { "$set": set.clone() })
        )?;
        if res.matched_count == 0 {
            self.met = true;
            return Err(conflict(
                "Someone else changed this at the same moment. Try again.",
            ));
        }
        Ok(())
    }
}

/// `values` as the organization's definition of `module` takes them, or its problems by field.
pub fn checked(records: &Records, org: &str, module: &str, values: &Values) -> ApiResult<Values> {
    let def = records.def_for(org);
    let m = portal_engine::records::module_of(&def, module)?;
    let mut out = portal_engine::values::normalize(m, values).map_err(ApiError::invalid)?;
    // Files come out as ids only; their name and type, which `links::check` filled in, stay with them.
    for f in m.fields.iter().filter(|f| f.kind == FieldType::File) {
        if let (Some(v), false) = (values.get(&f.key), out[&f.key].is_null()) {
            out.insert(f.key.clone(), v.clone());
        }
    }
    Ok(out)
}

fn to_bson<T: Serialize>(v: &T) -> ApiResult<Bson> {
    bson::to_bson(v).map_err(|e| ApiError::internal(&e))
}

/// The next number of a series ("orders" of an organization). Taken outside the transaction: a number is never used
/// twice, and one is skipped when the change that took it fails.
pub async fn next_number(records: &Records, org: &str, series: &str) -> ApiResult<i64> {
    let d = records
        .db
        .collection::<Document>(COUNTERS)
        .find_one_and_update(
            doc! { "_id": format!("{org}:{series}") },
            doc! { "$inc": { "n": 1_i64 } },
        )
        .upsert(true)
        .return_document(mongodb::options::ReturnDocument::After)
        .await?;
    Ok(1000 + d.and_then(|d| d.get_i64("n").ok()).unwrap_or(1))
}

/// The live record `id` of `module`, or 404 with `missing`.
pub async fn read(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    missing: &str,
) -> ApiResult<Stored> {
    records
        .coll(module)
        .find_one(doc! { "_id": id, "orgId": org, "deletedAt": Bson::Null })
        .await?
        .map(Stored::new)
        .ok_or_else(|| ApiError::not_found(missing))
}

/// What the version the caller saw must be.
pub fn same_version(before: &Stored, version: Option<i64>) -> ApiResult<()> {
    match version {
        Some(v) if v != before.view.version => Err(ApiError::conflict(before.view.json())),
        _ => Ok(()),
    }
}
