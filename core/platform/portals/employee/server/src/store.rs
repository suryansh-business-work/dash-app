//! Reading and saving this portal's records for one person. [`Me`] is who that is: the routes make it from the session
//! and the MCP tools from the connection, so no action takes an email the caller sent.

use crate::rules::{self, WorkRules, same_email, text};
use axum::http::StatusCode;
use mongodb::bson::{Bson, DateTime, Document, doc};
use mongodb::error::{Error, ErrorKind, WriteFailure};
use mongodb::options::ReturnDocument;
use portal_engine::def::Dir;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde_json::{Map, Value, json};
use std::future::Future;

pub const NO_RECORD: &str = "HR has not added your employee record yet";
/// One running action per person and kind (asking for leave, changing the bank account).
const LOCKS: &str = "_person_locks";
/// The last number given, per organization and module.
const COUNTERS: &str = "_counters";
/// A lock left by a server that stopped in the middle is free again after this.
const LOCK_MS: i64 = 15_000;

pub fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

pub fn clash(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, message)
}

pub fn changed_under_you() -> ApiError {
    clash("This record was changed a moment ago. Reload it and try again.")
}

/// The signed-in person in one organization.
#[derive(Clone, Copy)]
pub struct Me<'a> {
    pub records: &'a Records,
    pub org: &'a str,
    pub email: &'a str,
}

impl Me<'_> {
    pub fn actor(&self) -> Actor {
        Actor::person(self.email)
    }

    pub async fn profile(&self) -> ApiResult<Option<RecordView>> {
        profile_of(self.records, self.org, self.email).await
    }

    pub async fn own_profile(&self) -> ApiResult<RecordView> {
        self.profile()
            .await?
            .ok_or_else(|| ApiError::not_found(NO_RECORD))
    }

    /// The person's record while they work here; `ended` is the message once they left.
    pub async fn working(&self, ended: &str) -> ApiResult<RecordView> {
        let profile = self.own_profile().await?;
        if exited(&profile) {
            return Err(refuse(ended));
        }
        Ok(profile)
    }

    /// Their own records of a module with an owner field, in the module's default order.
    pub async fn mine(&self, module: &str) -> ApiResult<Vec<RecordView>> {
        let m = self.records.module(module)?;
        let owner = m
            .owner
            .clone()
            .ok_or_else(|| ApiError::not_found("No such module."))?;
        let mut items = owned_by(self.records, self.org, module, &owner, self.email).await?;
        items.retain(|r| !removed(r));
        let sort = &m.default_sort;
        items.sort_by(|a, b| {
            let order = if sort.field == "createdAt" {
                a.created_at.cmp(&b.created_at)
            } else {
                rules::compare(a.values.get(&sort.field), b.values.get(&sort.field))
            };
            if sort.dir == Dir::Desc {
                order.reverse()
            } else {
                order
            }
        });
        Ok(items)
    }

    /// A live record of `module` that is theirs, or 404 with `missing`.
    pub async fn own_record(&self, module: &str, id: &str, missing: &str) -> ApiResult<RecordView> {
        let gone = || ApiError::not_found(missing);
        let owner = self
            .records
            .module(module)?
            .owner
            .clone()
            .ok_or_else(gone)?;
        self.records
            .get(self.org, module, id)
            .await?
            .filter(|r| r.deleted_at.is_none() && !removed(r))
            .filter(|r| text(&r.values, &owner).is_some_and(|e| same_email(&e, self.email)))
            .ok_or_else(gone)
    }

    /// Changes some values of a record, refusing when someone else changed it since it was read.
    pub async fn save(
        &self,
        module: &str,
        current: &RecordView,
        set: Map<String, Value>,
    ) -> ApiResult<RecordView> {
        save(self.records, self.org, module, current, set, &self.actor()).await
    }

    /// Runs `work` while this person has no other `what` running, so two quick requests cannot both pass a check that
    /// reads first (a date already taken, a change already waiting).
    pub async fn alone<T>(
        &self,
        what: &str,
        work: impl Future<Output = ApiResult<T>>,
    ) -> ApiResult<T> {
        let locks = self.records.db.collection::<Document>(LOCKS);
        let key = format!("{}|{}|{what}", self.org, self.email.to_lowercase());
        let now = DateTime::now();
        let until = DateTime::from_millis(now.timestamp_millis() + LOCK_MS);
        let taken = locks
            .update_one(
                doc! { "_id": &key, "until": { "$lt": now } },
                doc! { "$set": { "until": until } },
            )
            .upsert(true)
            .await;
        if let Err(e) = taken {
            return Err(if duplicate(&e) {
                clash("Your last request is still being saved. Try again in a moment.")
            } else {
                e.into()
            });
        }
        let out = work.await;
        locks
            .delete_one(doc! { "_id": &key, "until": until })
            .await?;
        out
    }
}

pub fn duplicate(e: &Error) -> bool {
    matches!(&*e.kind, ErrorKind::Write(WriteFailure::WriteError(w)) if w.code == 11000)
}

pub async fn save(
    records: &Records,
    org: &str,
    module: &str,
    current: &RecordView,
    set: Map<String, Value>,
    actor: &Actor,
) -> ApiResult<RecordView> {
    let mut values = current.values.clone();
    values.extend(set);
    match records
        .update(org, module, &current.id, &values, current.version, actor)
        .await?
    {
        Outcome::Done(v) => Ok(v),
        Outcome::Conflict(_) => Err(changed_under_you()),
        Outcome::NotFound => Err(ApiError::not_found("That record no longer exists.")),
    }
}

/// The next number of a module in an organization: `EXP-00001`.
pub async fn next_number(
    records: &Records,
    org: &str,
    module: &str,
    prefix: &str,
) -> ApiResult<String> {
    let counters = records.db.collection::<Document>(COUNTERS);
    let next = || {
        counters
            .find_one_and_update(
                doc! { "_id": format!("{org}|{module}") },
                doc! { "$inc": { "n": 1_i64 } },
            )
            .upsert(true)
            .return_document(ReturnDocument::After)
    };
    let row = match next().await {
        // Two first ones at once: the other one made the counter.
        Err(e) if duplicate(&e) => next().await?,
        other => other?,
    };
    let n = row.and_then(|d| d.get_i64("n").ok()).unwrap_or(1);
    Ok(format!("{prefix}-{n:05}"))
}

/// Tells other portals about something that is no record of the definition; answers when it happened.
pub async fn announce(me: &Me<'_>, kind: &str, data: Value) -> ApiResult<String> {
    let ev = Envelope::new(kind, "employee", me.org, me.email, 0, data);
    if me.records.events {
        let outbox = me.records.db.collection::<Document>(OUTBOX);
        outbox.insert_one(ev.outbox_doc()).await?;
        me.records.outbox_ready.notify_one();
    }
    Ok(ev.occurred_at)
}

/// `{ key: value }` pairs as the values to save.
pub fn set<const N: usize>(pairs: [(&str, Value); N]) -> Map<String, Value> {
    pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

pub async fn every(records: &Records, org: &str, module: &str) -> ApiResult<Vec<RecordView>> {
    records.all(org, module, &Map::new()).await
}

/// Records of `module` whose `field` holds `email` (any letter case).
pub async fn owned_by(
    records: &Records,
    org: &str,
    module: &str,
    field: &str,
    email: &str,
) -> ApiResult<Vec<RecordView>> {
    Ok(every(records, org, module)
        .await?
        .into_iter()
        .filter(|r| text(&r.values, field).is_some_and(|e| same_email(&e, email)))
        .collect())
}

pub async fn profile_of(
    records: &Records,
    org: &str,
    email: &str,
) -> ApiResult<Option<RecordView>> {
    Ok(owned_by(records, org, "profiles", "email", email)
        .await?
        .into_iter()
        .next())
}

pub fn exited(p: &RecordView) -> bool {
    text(&p.values, "status").as_deref() == Some("exited")
}

/// Today's day key where the organization is: the time zone of HR's settings, else (none, or one that the database
/// does not know) the one of Admin's app settings.
pub async fn today(records: &Records, org: &str) -> String {
    let set = doc! { "$gt": ["$values.timeZone", ""] };
    let zone = doc! { "$cond": [set, "$values.timeZone", Bson::Null] };
    let day = doc! { "$dateToString": { "date": "$$NOW", "format": "%Y-%m-%d", "timezone": zone } };
    let read = async {
        let mut rows = records
            .coll("work-rules")
            .aggregate([
                doc! { "$match": { "orgId": org, "deletedAt": Bson::Null } },
                doc! { "$sort": { "createdAt": 1 } },
                doc! { "$limit": 1 },
                doc! { "$project": { "_id": 0, "day": day } },
            ])
            .await
            .ok()?;
        rows.advance().await.ok()?.then_some(())?;
        let row: Document = rows.deserialize_current().ok()?;
        row.get_str("day").ok().map(str::to_owned)
    };
    match read.await {
        Some(day) => day,
        None => records.today(org).await,
    }
}

pub async fn work_rules(records: &Records, org: &str) -> ApiResult<WorkRules> {
    let all = every(records, org, "work-rules").await?;
    let pick = all
        .iter()
        .find(|r| text(&r.values, "name").as_deref() == Some("default"))
        .or_else(|| all.first());
    Ok(WorkRules::from_values(pick.map(|r| &r.values)))
}

pub async fn holiday_values(records: &Records, org: &str) -> ApiResult<Vec<Map<String, Value>>> {
    Ok(every(records, org, "holidays")
        .await?
        .into_iter()
        .map(|r| r.values)
        .collect())
}

/// HR's balances for the person (`profiles.leaveBalances`, JSON text).
pub fn balances_of(p: &RecordView) -> Option<Value> {
    text(&p.values, "leaveBalances").and_then(|s| serde_json::from_str(&s).ok())
}

pub fn view(r: &RecordView) -> Value {
    serde_json::to_value(r).unwrap_or(Value::Null)
}

pub fn views(all: &[RecordView]) -> Value {
    json!(all.iter().map(view).collect::<Vec<_>>())
}

/// Did HR take this record back (or is it not out yet)? It stays here, unseen.
pub fn removed(r: &RecordView) -> bool {
    r.values.get("removed").and_then(Value::as_bool) == Some(true)
}

/// The people who report to `email`.
pub fn reports_of<'a>(profiles: &'a [RecordView], email: &str) -> Vec<&'a RecordView> {
    profiles
        .iter()
        .filter(|p| text(&p.values, "managerEmail").is_some_and(|m| same_email(&m, email)))
        .collect()
}

pub fn status_is(r: &RecordView, status: &str) -> bool {
    text(&r.values, "status").as_deref() == Some(status)
}
