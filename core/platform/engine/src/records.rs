//! Records of one portal's modules, kept per organization in the portal's own database. Every write checks the
//! values, keeps a version for optimistic concurrency, soft-deletes, and queues an event in `_outbox` (in the same
//! transaction when MongoDB runs as a replica set).

use crate::def::{Dir, FieldType, Module, PortalDef};
use crate::error::{ApiError, ApiResult};
use crate::events::{Envelope, OUTBOX};
use crate::files;
use crate::live::{Audience, LiveEvent};
use crate::values::{FieldErrors, is_id, normalize, stamp};
use futures::TryStreamExt;
use mongodb::bson::{self, Bson, DateTime, Document, Regex, doc};
use mongodb::error::TRANSIENT_TRANSACTION_ERROR;
use mongodb::{Client, ClientSession, Collection, Database, IndexModel};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

pub const PAGE_SIZES: [i64; 4] = [10, 25, 50, 100];
const BOARD_LIMIT: i64 = 50;
/// The most records [`Records::all`] returns: a whole organization's people, a year of leave.
pub const ALL_MAX: i64 = 5000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecordView {
    pub id: String,
    pub values: Map<String, Value>,
    pub created_at: String,
    pub updated_at: String,
    pub created_by: String,
    pub updated_by: String,
    pub version: i64,
    pub deleted_at: Option<String>,
    pub source: Option<String>,
    /// For each `ref` field with a value: `{ id, title, deleted }` of the linked record (`title` null when it no
    /// longer exists). Filled by [`Records::with_refs`] for API answers; empty elsewhere.
    pub refs: Map<String, Value>,
}

fn iso(d: Option<&Bson>) -> Option<String> {
    match d {
        Some(Bson::DateTime(d)) => Some(stamp(*d)),
        _ => None,
    }
}

impl RecordView {
    pub fn from_doc(d: &Document) -> Self {
        let values = match d.get("values") {
            Some(Bson::Document(v)) => match Bson::Document(v.clone()).into_relaxed_extjson() {
                Value::Object(m) => m,
                _ => Map::new(),
            },
            _ => Map::new(),
        };
        Self {
            id: d.get_str("_id").unwrap_or_default().to_owned(),
            values,
            created_at: iso(d.get("createdAt")).unwrap_or_default(),
            updated_at: iso(d.get("updatedAt")).unwrap_or_default(),
            created_by: d.get_str("createdBy").unwrap_or_default().to_owned(),
            updated_by: d.get_str("updatedBy").unwrap_or_default().to_owned(),
            version: d.get_i64("version").unwrap_or(0),
            deleted_at: iso(d.get("deletedAt")),
            source: d.get_str("source").ok().map(str::to_owned),
            refs: Map::new(),
        }
    }
    pub fn json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Who writes, and how many reactions led here (events from a reaction carry `hops + 1`).
#[derive(Debug, Clone)]
pub struct Actor {
    pub email: String,
    pub hops: u32,
}

impl Actor {
    pub fn person(email: &str) -> Self {
        Self {
            email: email.to_owned(),
            hops: 0,
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct ListQuery {
    pub q: Option<String>,
    pub page: u64,
    pub page_size: i64,
    pub sort: Option<String>,
    pub dir: Option<Dir>,
    pub filters: Vec<(String, String)>,
    pub deleted: bool,
    /// Only records whose owner field (`Module::owner`) holds this email: a member's view of an owned module.
    pub owner: Option<String>,
    /// Leave `private` fields out of the search: for callers that are not shown them.
    pub shareable: bool,
}

pub enum Outcome {
    Done(RecordView),
    NotFound,
    Conflict(RecordView),
}

#[derive(Clone)]
pub struct Records {
    pub db: Database,
    pub client: Client,
    /// The definition every organization starts with; [`Records::def_for`] is the one an organization uses.
    pub def: Arc<PortalDef>,
    /// The definitions of the organizations that made their own lists or chose a currency (`setup`).
    pub(crate) org_defs: crate::setup::OrgDefs,
    /// MongoDB runs as a replica set, so a write and its event commit together.
    pub transactions: bool,
    /// Events are on (`AMQP_URL` set): writes queue events in `_outbox`.
    pub events: bool,
    pub outbox_ready: Arc<Notify>,
    /// The portal's extension, if it has one.
    pub ext: Option<Arc<dyn crate::extension::Extension>>,
    /// The shared building blocks the extension turned on (jobs, schedules, AI prompts, …), checked at startup.
    pub hooks: Arc<crate::extension::Hooks>,
    /// Live push to the browsers of this portal (`live.rs`).
    pub live: crate::live::Live,
    /// Wakes the job workers when a job starts.
    pub(crate) jobs_wake: Arc<Notify>,
    /// What each organization connected for lookups (`lookups.rs`), as last answered.
    pub(crate) lookup_state: Arc<crate::lookups::State>,
    /// Answers to expensive reads, kept for a minute (`cache.rs`). Never the source of truth.
    pub(crate) cache: crate::cache::Cache,
    /// What the other portals said they are made of (`definitions.rs`).
    pub(crate) shelf: Arc<crate::definitions::Shelf>,
    /// How often this server told the Logs portal about its own errors (`screen_errors`).
    pub(crate) faults: Arc<crate::ratelimit::RateLimiter>,
    /// The rate limits on this portal's own requests (`limits`).
    pub(crate) traffic: Arc<crate::limits::Traffic>,
    /// How many requests came, how many failed and how long they took (`pace`).
    pub(crate) pace: Arc<crate::pace::Pace>,
    /// Whether this portal is closed for a while (`modes`).
    pub mode: Arc<crate::modes::Mode>,
    /// Who used this portal since the last time it was told (`presence`).
    pub(crate) presence: Arc<crate::presence::Presence>,
}

/// Runs a MongoDB action inside the session when there is one.
macro_rules! in_tx {
    ($tx:expr, $action:expr) => {
        match $tx.as_mut() {
            Some(s) => $action.session(s).await,
            None => $action.await,
        }
    };
}

/// What happens to a record itself.
#[derive(Clone, Copy)]
enum Write<'a> {
    New(&'a Document),
    /// The new fields of the record that still is as `found` says.
    Change {
        found: &'a Document,
        set: &'a Document,
    },
}

/// A row written together with a record: its collection, and the row when there is one.
type Next = (&'static str, Option<Document>);

/// A module of a definition, or "No such module.".
pub fn module_of<'a>(def: &'a PortalDef, id: &str) -> ApiResult<&'a Module> {
    def.module(id)
        .ok_or_else(|| ApiError::not_found("No such module."))
}

pub fn escape(s: &str) -> String {
    regex::escape(s)
}

impl Records {
    /// Is `view` visible to a viewer limited to `owner` (None: sees everything)?
    pub fn owns(module: &Module, owner: Option<&str>, view: &RecordView) -> bool {
        match (&module.owner, owner) {
            (Some(field), Some(email)) => {
                view.values.get(field).and_then(Value::as_str) == Some(email)
            }
            _ => true,
        }
    }

    pub fn coll(&self, module: &str) -> Collection<Document> {
        self.db.collection(module)
    }

    /// A record's values without the fields marked `private`: what may leave the portal's own pages.
    pub fn shareable(&self, module: &str, values: &Map<String, Value>) -> Map<String, Value> {
        let m = self.def.module(module);
        values
            .iter()
            .filter(|(k, _)| !m.and_then(|m| m.field(k)).is_some_and(|f| f.private))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// A module as defined. What checks or names choices needs the organization's own: [`Records::def_for`].
    pub fn module(&self, id: &str) -> ApiResult<&Module> {
        module_of(&self.def, id)
    }

    /// Indexes every module needs: by organization and time, by filter field, by source record.
    pub async fn ensure_indexes(&self) -> Result<(), mongodb::error::Error> {
        for m in &self.def.modules {
            let mut indexes = vec![
                IndexModel::builder()
                    .keys(doc! { "orgId": 1, "deletedAt": 1, "createdAt": -1 })
                    .build(),
                IndexModel::builder()
                    .keys(doc! { "orgId": 1, "deletedAt": 1, "updatedAt": -1 })
                    .build(),
                IndexModel::builder()
                    .keys(doc! { "orgId": 1, "source": 1 })
                    .build(),
            ];
            for f in m
                .fields
                .iter()
                .filter(|f| f.filter || m.board_field.as_deref() == Some(&f.key))
            {
                indexes.push(
                    IndexModel::builder()
                        .keys(doc! { "orgId": 1, format!("values.{}", f.key): 1 })
                        .build(),
                );
            }
            self.coll(&m.id).create_indexes(indexes).await?;
        }
        if self.ext.as_ref().is_some_and(|e| e.customers()) {
            crate::customer::ensure_indexes(&self.db).await?;
        }
        Ok(())
    }

    /// Live push to the browsers (`Live::publish` for the extension's own events).
    pub fn live(&self) -> &crate::live::Live {
        &self.live
    }

    /// Tells the browsers that may see the record that it changed (`record` event).
    async fn push_change(
        &self,
        org: &str,
        module: &Module,
        view: &RecordView,
        before: Option<&RecordView>,
        action: &str,
        actor: &Actor,
    ) {
        let audience = match &module.owner {
            None => Audience::everyone(),
            Some(field) => Audience::people(
                [Some(view), before]
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.values.get(field).and_then(Value::as_str))
                    .map(str::to_owned),
            ),
        };
        self.live
            .send(LiveEvent {
                org: org.to_owned(),
                name: "record".into(),
                data: json!({ "module": module.id, "id": view.id, "action": action, "version": view.version, "by": actor.email }),
                audience,
            })
            .await;
    }

    pub(crate) async fn begin(&self) -> ApiResult<Option<ClientSession>> {
        if !self.transactions {
            return Ok(None);
        }
        let mut s = self.client.start_session().await?;
        s.start_transaction().await?;
        Ok(Some(s))
    }

    pub(crate) async fn commit(&self, tx: Option<ClientSession>) -> ApiResult<()> {
        if let Some(mut s) = tx {
            s.commit_transaction().await?;
        }
        self.kept().await;
        Ok(())
    }

    /// After a write is safe: lists are read afresh, and its event goes out.
    async fn kept(&self) {
        self.cache.flush().await;
        if self.events {
            self.outbox_ready.notify_one();
        }
    }

    /// Writes a record together with what it leaves next to it: its event for the other portals, and its row in the
    /// change log. Answers whether the record still was as the change expects it. Somebody who writes at the same
    /// moment is waited for, whichever of the three they are in the way of, so the answer is never an error of the
    /// database.
    async fn keep(&self, module: &str, write: Write<'_>, next: &[Next]) -> ApiResult<bool> {
        let mut wait = 10;
        loop {
            match self.try_keep(module, write, next).await {
                Err(e) if e.contains_label(TRANSIENT_TRANSACTION_ERROR) && wait < 1000 => {
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                    wait *= 2;
                }
                Err(e) => return Err(e.into()),
                Ok(false) => return Ok(false),
                Ok(true) => {
                    self.kept().await;
                    return Ok(true);
                }
            }
        }
    }

    /// One try of [`Self::keep`]. Leaving early drops the session, which aborts the transaction.
    async fn try_keep(
        &self,
        module: &str,
        write: Write<'_>,
        next: &[Next],
    ) -> mongodb::error::Result<bool> {
        let mut tx = None;
        if self.transactions {
            let mut s = self.client.start_session().await?;
            s.start_transaction().await?;
            tx = Some(s);
        }
        let coll = self.coll(module);
        match write {
            Write::New(record) => {
                in_tx!(tx, coll.insert_one(record))?;
            }
            Write::Change { found, set } => {
                let action = coll.update_one(found.clone(), doc! { "$set": set });
                if in_tx!(tx, action)?.matched_count == 0 {
                    return Ok(false);
                }
            }
        }
        for (name, row) in next {
            if let Some(row) = row {
                in_tx!(tx, self.db.collection::<Document>(name).insert_one(row))?;
            }
        }
        if let Some(mut s) = tx {
            s.commit_transaction().await?;
        }
        Ok(true)
    }

    fn event_doc(
        &self,
        org: &str,
        module: &Module,
        action: &str,
        view: &RecordView,
        changed: Vec<String>,
        actor: &Actor,
    ) -> Option<Document> {
        if !self.events {
            return None;
        }
        let title = view
            .values
            .get(&module.title_field)
            .and_then(Value::as_str)
            .unwrap_or_default();
        let env = Envelope::new(
            &format!("{}.{}.{action}", self.def.id, module.id),
            &self.def.id,
            org,
            &actor.email,
            actor.hops,
            json!({ "id": view.id, "title": title, "values": view.values, "changed": changed, "source": view.source }),
        );
        Some(env.outbox_doc())
    }

    fn base(org: &str, deleted: bool) -> Document {
        if deleted {
            doc! { "orgId": org, "deletedAt": { "$ne": Bson::Null } }
        } else {
            doc! { "orgId": org, "deletedAt": Bson::Null }
        }
    }

    /// The list filter for a query: search, field filters, deleted or not.
    pub fn list_filter(module: &Module, org: &str, q: &ListQuery) -> ApiResult<Document> {
        let mut and: Vec<Document> = vec![Self::base(org, q.deleted)];
        if let (Some(field), Some(email)) = (&module.owner, &q.owner) {
            and.push(doc! { format!("values.{field}"): email });
        }
        if let Some(text) = q.q.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            let text: String = text.chars().take(100).collect();
            let pattern = Regex {
                pattern: escape(&text),
                options: "i".into(),
            };
            let ors: Vec<Document> = module
                .fields
                .iter()
                .filter(|f| f.search && !(q.shareable && f.private))
                .map(|f| doc! { format!("values.{}", f.key): pattern.clone() })
                .collect();
            if !ors.is_empty() {
                and.push(doc! { "$or": ors });
            }
        }
        for (key, value) in &q.filters {
            let field = module
                .field(key)
                .filter(|f| f.filter || module.board_field.as_deref() == Some(key.as_str()))
                .ok_or_else(|| ApiError::bad_request(format!("Cannot filter by {key}.")))?;
            let v = match field.kind {
                FieldType::Boolean => match value.as_str() {
                    "true" => Bson::Boolean(true),
                    "false" => Bson::Boolean(false),
                    _ => {
                        return Err(ApiError::bad_request(format!(
                            "{key} must be true or false."
                        )));
                    }
                },
                FieldType::Ref if is_id(value) => Bson::String(value.clone()),
                FieldType::Ref => {
                    return Err(ApiError::bad_request(format!("{key} takes a record id.")));
                }
                _ if field.has_option(value) => Bson::String(value.clone()),
                _ => {
                    return Err(ApiError::bad_request(format!(
                        "{value} is not an option of {key}."
                    )));
                }
            };
            and.push(doc! { format!("values.{key}"): v });
        }
        Ok(if and.len() == 1 {
            and.remove(0)
        } else {
            doc! { "$and": and }
        })
    }

    /// The sort of a list query (the module's default when it names none).
    pub(crate) fn sort_doc(module: &Module, q: &ListQuery) -> ApiResult<Document> {
        let field = q
            .sort
            .clone()
            .unwrap_or_else(|| module.default_sort.field.clone());
        let dir = q.dir.unwrap_or(if q.sort.is_some() {
            Dir::Asc
        } else {
            module.default_sort.dir
        });
        let path = match field.as_str() {
            "createdAt" | "updatedAt" => field.clone(),
            k if module.field(k).is_some() => format!("values.{k}"),
            _ => return Err(ApiError::bad_request(format!("Cannot sort by {field}."))),
        };
        let n = if dir == Dir::Asc { 1 } else { -1 };
        Ok(doc! { path: n, "_id": n })
    }

    pub async fn list(
        &self,
        org: &str,
        module_id: &str,
        q: &ListQuery,
    ) -> ApiResult<(Vec<RecordView>, u64)> {
        let def = self.def_for(org);
        let module = module_of(&def, module_id)?;
        if !PAGE_SIZES.contains(&q.page_size) {
            return Err(ApiError::bad_request("pageSize must be 10, 25, 50 or 100."));
        }
        if !crate::cache::may_keep(module) {
            return self.list_now(org, module, q).await;
        }
        let ask = Self::ask("list", org, &def, module, q);
        self.cache.read(&ask, self.list_now(org, module, q)).await
    }

    /// What the cache needs to know about a list or a board.
    fn ask<'a>(
        what: &'static str,
        org: &'a str,
        def: &'a Arc<PortalDef>,
        module: &Module,
        q: &ListQuery,
    ) -> crate::cache::Ask<'a> {
        crate::cache::Ask {
            org,
            def,
            what,
            modules: crate::cache::read_from(module).collect(),
            viewer: json!(q.owner),
            // Every part of the query, also one added later.
            query: format!("{} {q:?}", module.id),
        }
    }

    async fn list_now(
        &self,
        org: &str,
        module: &Module,
        q: &ListQuery,
    ) -> ApiResult<(Vec<RecordView>, u64)> {
        let page = q.page.clamp(1, 10_000);
        let filter = Self::list_filter(module, org, q)?;
        let coll = self.coll(&module.id);
        let total = coll.count_documents(filter.clone()).await?;
        #[allow(clippy::cast_sign_loss)]
        let docs: Vec<Document> = coll
            .find(filter)
            .sort(Self::sort_doc(module, q)?)
            .skip((page - 1) * q.page_size as u64)
            .limit(q.page_size)
            .await?
            .try_collect()
            .await?;
        let mut items: Vec<RecordView> = docs.iter().map(RecordView::from_doc).collect();
        self.with_refs(org, module, &mut items).await?;
        Ok((items, total))
    }

    /// `(title, deleted)` of the records among `ids` in `module_id`, by id: one query.
    pub async fn titles(
        &self,
        org: &str,
        module_id: &str,
        ids: &[String],
    ) -> ApiResult<HashMap<String, (String, bool)>> {
        let module = self.module(module_id)?;
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let path = format!("values.{}", module.title_field);
        let docs: Vec<Document> = self
            .coll(module_id)
            .find(doc! { "_id": { "$in": ids }, "orgId": org })
            .projection(doc! { &path: 1, "deletedAt": 1 })
            .await?
            .try_collect()
            .await?;
        Ok(docs
            .iter()
            .map(|d| {
                let title = d
                    .get_document("values")
                    .ok()
                    .and_then(|v| v.get_str(&module.title_field).ok())
                    .unwrap_or_default()
                    .to_owned();
                let deleted = !matches!(d.get("deletedAt"), None | Some(Bson::Null));
                (
                    d.get_str("_id").unwrap_or_default().to_owned(),
                    (title, deleted),
                )
            })
            .collect())
    }

    /// Fills `refs` of `views` (records of `module`): the linked records' titles, one query per linked module.
    pub async fn with_refs(
        &self,
        org: &str,
        module: &Module,
        views: &mut [RecordView],
    ) -> ApiResult<()> {
        let links: Vec<(&str, &str)> = module
            .fields
            .iter()
            .filter(|f| f.kind == FieldType::Ref)
            .filter_map(|f| Some((f.key.as_str(), f.module.as_deref()?)))
            .collect();
        let mut wanted: HashMap<&str, BTreeSet<String>> = HashMap::new();
        for (key, target) in &links {
            for v in views.iter() {
                if let Some(id) = v.values.get(*key).and_then(Value::as_str) {
                    wanted.entry(target).or_default().insert(id.to_owned());
                }
            }
        }
        let mut found: HashMap<&str, HashMap<String, (String, bool)>> = HashMap::new();
        for (target, ids) in wanted {
            let ids: Vec<String> = ids.into_iter().collect();
            found.insert(target, self.titles(org, target, &ids).await?);
        }
        for v in views.iter_mut() {
            for (key, target) in &links {
                let Some(id) = v.values.get(*key).and_then(Value::as_str) else {
                    continue;
                };
                let hit = found.get(target).and_then(|t| t.get(id));
                let link = json!({ "id": id, "title": hit.map(|h| &h.0), "deleted": hit.is_none_or(|h| h.1) });
                v.refs.insert((*key).to_owned(), link);
            }
        }
        Ok(())
    }

    /// Checks `ref` and `file` values against the database. A linked record must exist in this organization and
    /// not be deleted; a file must have been uploaded to this organization and fit the field (type and size), and
    /// takes its stored `{ id, name, mime, size }`. Values that `current` (the record before an update) already
    /// holds are kept as they are, so a link to a record deleted since does not block other changes.
    async fn check_links(
        &self,
        org: &str,
        module: &Module,
        values: &mut Map<String, Value>,
        current: Option<&Map<String, Value>>,
    ) -> ApiResult<()> {
        let mut errors = FieldErrors::new();
        for f in &module.fields {
            let Some(value) = values.get(&f.key).filter(|v| !v.is_null()).cloned() else {
                continue;
            };
            let before = current.and_then(|c| c.get(&f.key));
            match f.kind {
                FieldType::Ref => {
                    if before == Some(&value) {
                        continue;
                    }
                    let target = self.module(f.module.as_deref().unwrap_or_default())?;
                    let id = value.as_str().unwrap_or_default();
                    let live = self
                        .coll(&target.id)
                        .count_documents(doc! { "_id": id, "orgId": org, "deletedAt": Bson::Null })
                        .await?;
                    if live == 0 {
                        errors.insert(
                            f.key.clone(),
                            format!("Choose an existing {}.", target.singular.to_lowercase()),
                        );
                    }
                }
                FieldType::File => {
                    let as_list = |v: &Value| match v {
                        Value::Array(a) => a.clone(),
                        Value::Null => vec![],
                        one => vec![one.clone()],
                    };
                    let kept = before.map(as_list).unwrap_or_default();
                    let id_of = |v: &Value| v.get("id").and_then(Value::as_str).map(str::to_owned);
                    let ids: Vec<String> = as_list(&value).iter().filter_map(id_of).collect();
                    let fresh: Vec<String> = ids
                        .iter()
                        .filter(|id| !kept.iter().any(|k| id_of(k).as_ref() == Some(*id)))
                        .cloned()
                        .collect();
                    let stored = files::lookup(&self.db, org, &fresh).await?;
                    let mut out: Vec<Value> = Vec::new();
                    let mut problem = None;
                    for id in &ids {
                        if let Some(k) = kept.iter().find(|k| id_of(k).as_ref() == Some(id)) {
                            out.push(k.clone());
                        } else if let Some(m) = stored.get(id) {
                            if !f.accepts(&m.mime) {
                                problem =
                                    Some(format!("{} does not take {} files.", f.label, m.mime));
                            } else if m.size > f.max_bytes() {
                                problem = Some(format!(
                                    "Use files of at most {} MB.",
                                    f.max_bytes() / (1024 * 1024)
                                ));
                            }
                            out.push(m.json());
                        } else {
                            problem = Some("A file is missing: upload it again.".into());
                        }
                    }
                    match problem {
                        Some(p) => {
                            errors.insert(f.key.clone(), p);
                        }
                        None => {
                            let v = if f.multiple {
                                Value::Array(out)
                            } else {
                                out.into_iter().next().unwrap_or(Value::Null)
                            };
                            values.insert(f.key.clone(), v);
                        }
                    }
                }
                _ => {}
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(ApiError::invalid(errors))
        }
    }

    /// Columns for the board field's options (≤ 50 cards each), and "Other" for records without a known option.
    pub async fn board(&self, org: &str, module_id: &str, q: &ListQuery) -> ApiResult<Vec<Value>> {
        let def = self.def_for(org);
        let module = module_of(&def, module_id)?;
        if !crate::cache::may_keep(module) {
            return self.board_now(org, module, q).await;
        }
        let ask = Self::ask("board", org, &def, module, q);
        self.cache.read(&ask, self.board_now(org, module, q)).await
    }

    async fn board_now(&self, org: &str, module: &Module, q: &ListQuery) -> ApiResult<Vec<Value>> {
        let board = module
            .board_field
            .as_deref()
            .ok_or_else(|| ApiError::bad_request("This module has no board."))?;
        let field = module
            .field(board)
            .ok_or_else(|| ApiError::bad_request("This module has no board."))?;
        let mut q = q.clone();
        q.filters.retain(|(k, _)| k != board);
        let base = Self::list_filter(module, org, &q)?;
        let path = format!("values.{board}");
        let coll = self.coll(&module.id);
        let mut columns = Vec::new();
        let known: Vec<&str> = field.options.iter().map(|o| o.value.as_str()).collect();
        // Columns that show only when something is in them: hidden options, and "Other".
        let mut specs: Vec<(String, String, Bson, bool)> = field
            .options
            .iter()
            .map(|o| {
                (
                    o.value.clone(),
                    o.label.clone(),
                    Bson::String(o.value.clone()),
                    o.hidden,
                )
            })
            .collect();
        specs.push((
            String::new(),
            "Other".into(),
            bson::bson!({ "$nin": known }),
            true,
        ));
        let mut cards: Vec<RecordView> = Vec::new();
        for (value, label, cond, when_used) in specs {
            let filter = doc! { "$and": [base.clone(), { &path: cond }] };
            let total = coll.count_documents(filter.clone()).await?;
            if when_used && total == 0 {
                continue;
            }
            let docs: Vec<Document> = coll
                .find(filter)
                .sort(doc! { "updatedAt": -1, "_id": -1 })
                .limit(BOARD_LIMIT)
                .await?
                .try_collect()
                .await?;
            columns.push((value, label, total, docs.len()));
            cards.extend(docs.iter().map(RecordView::from_doc));
        }
        // Links of every card at once.
        self.with_refs(org, module, &mut cards).await?;
        let mut cards = cards.into_iter();
        Ok(columns
            .into_iter()
            .map(|(value, label, total, n)| {
                let items: Vec<RecordView> = cards.by_ref().take(n).collect();
                json!({ "value": value, "label": label, "total": total, "items": items })
            })
            .collect())
    }

    pub async fn get(&self, org: &str, module_id: &str, id: &str) -> ApiResult<Option<RecordView>> {
        self.module(module_id)?;
        let d = self
            .coll(module_id)
            .find_one(doc! { "_id": id, "orgId": org })
            .await?;
        Ok(d.as_ref().map(RecordView::from_doc))
    }

    /// Every live record of a module whose values equal `matching` (`{ "status": "active" }`), oldest first, at most
    /// [`ALL_MAX`]. For extensions that work on a whole set (a payroll run, the leave of a year), not for pages.
    pub async fn all(
        &self,
        org: &str,
        module_id: &str,
        matching: &Map<String, Value>,
    ) -> ApiResult<Vec<RecordView>> {
        self.module(module_id)?;
        let mut filter = Self::base(org, false);
        for (k, v) in matching {
            filter.insert(
                format!("values.{k}"),
                bson::to_bson(v).map_err(|e| ApiError::internal(&e))?,
            );
        }
        let docs: Vec<Document> = self
            .coll(module_id)
            .find(filter)
            .sort(doc! { "createdAt": 1, "_id": 1 })
            .limit(ALL_MAX)
            .await?
            .try_collect()
            .await?;
        Ok(docs.iter().map(RecordView::from_doc).collect())
    }

    pub async fn find_by_source(
        &self,
        org: &str,
        module_id: &str,
        source: &str,
    ) -> ApiResult<Option<RecordView>> {
        let d = self
            .coll(module_id)
            .find_one(doc! { "orgId": org, "source": source, "deletedAt": Bson::Null })
            .await?;
        Ok(d.as_ref().map(RecordView::from_doc))
    }

    async fn check_unique(
        &self,
        org: &str,
        module: &Module,
        values: &Map<String, Value>,
        except: Option<&str>,
    ) -> ApiResult<()> {
        for set in &module.unique {
            let mut filter = Self::base(org, false);
            let mut complete = true;
            for k in set {
                match values.get(k) {
                    Some(v) if !v.is_null() => {
                        filter.insert(
                            format!("values.{k}"),
                            bson::to_bson(v).map_err(|e| ApiError::internal(&e))?,
                        );
                    }
                    _ => complete = false,
                }
            }
            if let Some(id) = except {
                filter.insert("_id", doc! { "$ne": id });
            }
            if complete && self.coll(&module.id).count_documents(filter).await? > 0 {
                let mut errors = FieldErrors::new();
                for k in set {
                    let label = module.field(k).map_or(k.as_str(), |f| f.label.as_str());
                    errors.insert(
                        k.clone(),
                        format!(
                            "Another {} already uses this {}.",
                            module.singular.to_lowercase(),
                            label.to_lowercase()
                        ),
                    );
                }
                return Err(ApiError::invalid(errors));
            }
        }
        Ok(())
    }

    fn values_bson(values: &Map<String, Value>) -> ApiResult<Bson> {
        bson::to_bson(values).map_err(|e| ApiError::internal(&e))
    }

    /// Lets the portal's extension look at a write that does not come from its own routes
    /// ([`crate::extension::Extension::before_write`]); answers the values to save.
    pub(crate) async fn prepare(
        &self,
        mut draft: crate::extension::Draft,
    ) -> ApiResult<Map<String, Value>> {
        if let Some(ext) = self.ext.clone() {
            ext.before_write(self, &mut draft).await?;
        }
        Ok(draft.values)
    }

    pub async fn create(
        &self,
        org: &str,
        module_id: &str,
        input: &Map<String, Value>,
        source: Option<String>,
        actor: &Actor,
    ) -> ApiResult<RecordView> {
        let def = self.def_for(org);
        let module = module_of(&def, module_id)?;
        let mut values = normalize(module, input).map_err(ApiError::invalid)?;
        self.check_links(org, module, &mut values, None).await?;
        self.check_unique(org, module, &values, None).await?;
        let now = DateTime::now();
        let record = doc! {
            "_id": uuid::Uuid::new_v4().simple().to_string(),
            "orgId": org,
            "values": Self::values_bson(&values)?,
            "createdAt": now, "updatedAt": now,
            "createdBy": &actor.email, "updatedBy": &actor.email,
            "version": 1_i64,
            "deletedAt": Bson::Null,
            "source": source.map_or(Bson::Null, Bson::String),
        };
        let view = RecordView::from_doc(&record);
        let changed = values
            .iter()
            .filter(|(_, v)| !v.is_null())
            .map(|(k, _)| k.clone())
            .collect();
        let event = self.event_doc(org, module, "created", &view, changed, actor);
        let log = crate::changes::row(module, org, "created", None, &view);
        let next = [(OUTBOX, event), (crate::changes::CHANGES, log)];
        self.keep(module_id, Write::New(&record), &next).await?;
        self.push_change(org, module, &view, None, "created", actor)
            .await;
        let files = crate::file_events::changes(module, &view.id, None, &view.values);
        crate::file_events::moved(self, org, &files, &actor.email).await;
        Ok(view)
    }

    pub async fn update(
        &self,
        org: &str,
        module_id: &str,
        id: &str,
        input: &Map<String, Value>,
        version: i64,
        actor: &Actor,
    ) -> ApiResult<Outcome> {
        let def = self.def_for(org);
        let module = module_of(&def, module_id)?;
        let Some(current) = self
            .get(org, module_id, id)
            .await?
            .filter(|r| r.deleted_at.is_none())
        else {
            return Ok(Outcome::NotFound);
        };
        if current.version != version {
            return Ok(Outcome::Conflict(current));
        }
        let mut input = input.clone();
        crate::own_fields::keep(module, &mut input, &current.values);
        let mut values = normalize(module, &input).map_err(ApiError::invalid)?;
        self.check_links(org, module, &mut values, Some(&current.values))
            .await?;
        self.check_unique(org, module, &values, Some(id)).await?;
        let changed: Vec<String> = module
            .fields
            .iter()
            .filter(|f| {
                current.values.get(&f.key).unwrap_or(&Value::Null)
                    != values.get(&f.key).unwrap_or(&Value::Null)
            })
            .map(|f| f.key.clone())
            .collect();
        let now = DateTime::now();
        let set = doc! { "values": Self::values_bson(&values)?, "updatedAt": now, "updatedBy": &actor.email, "version": version + 1 };
        let mut view = current.clone();
        view.values = values;
        view.version = version + 1;
        view.updated_by.clone_from(&actor.email);
        view.updated_at = stamp(now);
        let event = self.event_doc(org, module, "updated", &view, changed, actor);
        let log = crate::changes::row(module, org, "updated", Some(&current), &view);
        let found = doc! { "_id": id, "orgId": org, "version": version, "deletedAt": Bson::Null };
        let next = [(OUTBOX, event), (crate::changes::CHANGES, log)];
        let (found, set) = (&found, &set);
        let write = Write::Change { found, set };
        if !self.keep(module_id, write, &next).await? {
            return Ok(match self.get(org, module_id, id).await? {
                Some(r) if r.deleted_at.is_none() => Outcome::Conflict(r),
                _ => Outcome::NotFound,
            });
        }
        self.push_change(org, module, &view, Some(&current), "updated", actor)
            .await;
        let files = crate::file_events::changes(module, id, Some(&current.values), &view.values);
        crate::file_events::moved(self, org, &files, &actor.email).await;
        Ok(Outcome::Done(view))
    }

    /// Soft delete (`deleted = true`) or restore. `version` is checked when given.
    pub async fn set_deleted(
        &self,
        org: &str,
        module_id: &str,
        id: &str,
        deleted: bool,
        version: Option<i64>,
        actor: &Actor,
    ) -> ApiResult<Outcome> {
        let module = self.module(module_id)?;
        let Some(current) = self
            .get(org, module_id, id)
            .await?
            .filter(|r| r.deleted_at.is_some() != deleted)
        else {
            return Ok(Outcome::NotFound);
        };
        let version = version.unwrap_or(current.version);
        if current.version != version {
            return Ok(Outcome::Conflict(current));
        }
        if !deleted {
            self.check_unique(org, module, &current.values, Some(id))
                .await?;
        }
        let now = DateTime::now();
        let mut view = current.clone();
        view.version = version + 1;
        view.updated_by.clone_from(&actor.email);
        view.updated_at = stamp(now);
        view.deleted_at = deleted.then(|| view.updated_at.clone());
        let action = if deleted { "deleted" } else { "restored" };
        let event = self.event_doc(org, module, action, &view, vec![], actor);
        let log = crate::changes::row(module, org, action, Some(&current), &view);
        let set = doc! { "deletedAt": if deleted { Bson::DateTime(now) } else { Bson::Null }, "updatedAt": now, "updatedBy": &actor.email, "version": version + 1 };
        let found = doc! { "_id": id, "orgId": org, "version": version };
        let next = [(OUTBOX, event), (crate::changes::CHANGES, log)];
        let (found, set) = (&found, &set);
        let write = Write::Change { found, set };
        if !self.keep(module_id, write, &next).await? {
            return Ok(match self.get(org, module_id, id).await? {
                Some(r) => Outcome::Conflict(r),
                None => Outcome::NotFound,
            });
        }
        self.push_change(org, module, &view, None, action, actor)
            .await;
        Ok(Outcome::Done(view))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module() -> Module {
        PortalDef::parse(crate::testdata::SAMPLE)
            .unwrap()
            .modules
            .remove(0)
    }

    #[test]
    fn builds_list_filters() {
        let m = module();
        let q = ListQuery {
            q: Some(" a.c ".into()),
            filters: vec![("stage".into(), "won".into())],
            ..Default::default()
        };
        let f = Records::list_filter(&m, "acme", &q).unwrap();
        let and = f.get_array("$and").unwrap();
        assert_eq!(and.len(), 3);
        assert!(format!("{f}").contains(r"a\.c"), "{f}");
        assert!(
            Records::list_filter(
                &m,
                "acme",
                &ListQuery {
                    filters: vec![("stage".into(), "zzz".into())],
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert!(
            Records::list_filter(
                &m,
                "acme",
                &ListQuery {
                    filters: vec![("name".into(), "x".into())],
                    ..Default::default()
                }
            )
            .is_err()
        );
        let deleted = Records::list_filter(
            &m,
            "acme",
            &ListQuery {
                deleted: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(deleted.get_document("deletedAt").is_ok());
    }

    #[test]
    fn builds_sorts() {
        let m = module();
        assert_eq!(
            Records::sort_doc(&m, &ListQuery::default()).unwrap(),
            doc! { "createdAt": -1, "_id": -1 }
        );
        let q = ListQuery {
            sort: Some("value".into()),
            ..Default::default()
        };
        assert_eq!(
            Records::sort_doc(&m, &q).unwrap(),
            doc! { "values.value": 1, "_id": 1 }
        );
        assert!(
            Records::sort_doc(
                &m,
                &ListQuery {
                    sort: Some("nope".into()),
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
}
