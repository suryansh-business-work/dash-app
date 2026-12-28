//! What every route shares: who is asking, record reads and writes, the portal's own collections and the run log.

use axum::Json;
use axum::http::{HeaderMap, StatusCode};
use mongodb::Database;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::{AppState, limited};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// Clicks on short links (one document per click).
pub const CLICKS: &str = "_link_clicks";
/// Per-organization link privacy settings.
pub const POLICY: &str = "_link_policy";
/// People added to, removed from or saved in an audience list by hand or by a snapshot.
pub const MEMBERS: &str = "_audience_members";
/// One follower count per account and day.
pub const SNAPSHOTS: &str = "_follower_snapshots";
/// Contact stage changes, for the funnel and time in stage.
pub const STAGE_MOVES: &str = "_stage_moves";
/// Automation runs (scheduled publishing, sequence sends, refreshes), for Activity.
pub const RUNS: &str = "_runs";
/// Mail preference changes.
pub const PREFERENCE_EVENTS: &str = "_preference_events";
/// Coupon redemptions.
pub const REDEMPTIONS: &str = "_redemptions";
/// Pop-ups a visitor closed.
pub const POPUP_SEEN: &str = "_popup_seen";
/// The portal's own signing key.
pub const SETTINGS: &str = "_marketing_settings";

pub struct Viewer {
    pub email: String,
    /// Owners, admins and platform admins.
    pub manager: bool,
}

pub async fn viewer(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Viewer> {
    let (user, access) = state.org(headers, org).await?;
    Ok(Viewer {
        manager: !limited(&user, &access),
        email: user.email,
    })
}

pub async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<Viewer> {
    let v = viewer(state, headers, org).await?;
    if v.manager {
        Ok(v)
    } else {
        Err(ApiError::forbidden(
            "Only an owner or admin of the organization can do this.",
        ))
    }
}

/// A read route: whoever may open the portal gets the answer of `read` as JSON.
pub async fn shown(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    read: impl AsyncFnOnce(&Records) -> ApiResult<Value>,
) -> ApiResult<Json<Value>> {
    viewer(state, headers, org).await?;
    Ok(Json(read(&state.records).await?))
}

pub fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

pub fn conflict(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, message)
}

pub fn fields<M: AsRef<str>>(problems: &[(&str, M)]) -> ApiError {
    let mut f = FieldErrors::new();
    for (k, m) in problems {
        f.entry((*k).to_owned())
            .or_insert_with(|| m.as_ref().to_owned());
    }
    ApiError::invalid(f)
}

pub async fn every(records: &Records, org: &str, module: &str) -> ApiResult<Vec<RecordView>> {
    records.all(org, module, &Map::new()).await
}

/// A live record or 404.
pub async fn live(records: &Records, org: &str, module: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, module, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("That record no longer exists."))
}

/// The records somebody picked, 1 to `most`, all of this organization and still there.
pub async fn picked(
    records: &Records,
    org: &str,
    module: &str,
    ids: &[String],
    most: usize,
) -> ApiResult<Vec<RecordView>> {
    if ids.is_empty() || ids.len() > most {
        return Err(refuse(format!("Pick 1 to {most} of them.")));
    }
    let mut out = Vec::new();
    for id in ids {
        out.push(live(records, org, module, id).await?);
    }
    Ok(out)
}

/// Tells the other portals something that is no record change of this portal.
pub async fn tell(
    records: &Records,
    org: &str,
    kind: &str,
    actor: &str,
    data: Value,
) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let ev = Envelope::new(kind, "marketing", org, actor, 0, data);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    Ok(())
}

/// Changes some values of a record, keeping the rest.
pub async fn save(
    records: &Records,
    org: &str,
    module: &str,
    current: &RecordView,
    set: Map<String, Value>,
    actor: &str,
) -> ApiResult<RecordView> {
    // A post on its way out needs pictures and videos its network can fetch.
    let leaves = module == "posts" && set.get("status").is_some_and(|s| s == "queued");
    let mut values = current.values.clone();
    for (k, v) in set {
        values.insert(k, v);
    }
    if leaves {
        crate::post_files::open(&mut values, org, actor).await?;
    }
    match records
        .update(
            org,
            module,
            &current.id,
            &values,
            current.version,
            &Actor::person(actor),
        )
        .await?
    {
        Outcome::Done(v) => Ok(v),
        Outcome::Conflict(_) => Err(conflict(
            "This record was changed a moment ago. Reload it and try again.",
        )),
        Outcome::NotFound => Err(ApiError::not_found("That record no longer exists.")),
    }
}

/// The organization's saved settings of one `kind`, or the defaults.
pub async fn settings<T: DeserializeOwned + Default>(
    records: &Records,
    org: &str,
    kind: &str,
) -> ApiResult<T> {
    let d = records
        .db
        .collection::<Document>(SETTINGS)
        .find_one(doc! { "_id": format!("{kind}:{org}") })
        .await?;
    Ok(d.and_then(|d| d.get_document("settings").ok().cloned())
        .and_then(|s| mongodb::bson::from_document(s).ok())
        .unwrap_or_default())
}

pub async fn keep_settings<T: Serialize>(
    records: &Records,
    org: &str,
    kind: &str,
    settings: &T,
    by: &str,
) -> ApiResult<()> {
    let body = mongodb::bson::to_bson(settings).map_err(|e| ApiError::internal(&e))?;
    records
        .db
        .collection::<Document>(SETTINGS)
        .update_one(
            doc! { "_id": format!("{kind}:{org}") },
            doc! { "$set": { "orgId": org, "settings": body, "updatedBy": by, "updatedAt": crate::util::now_ms() } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// One step of a run.
pub struct RunStep {
    pub label: String,
    pub ok: bool,
    pub detail: String,
}

/// Logs an automation run for Activity: completed when every step went well, failed when none did, partial between.
/// Nothing is logged for a run without steps.
pub async fn log_run(
    db: &Database,
    org: &str,
    workflow: &str,
    name: &str,
    trigger: &str,
    started: i64,
    steps: &[RunStep],
) {
    if steps.is_empty() {
        return;
    }
    let failed = steps.iter().filter(|s| !s.ok).count();
    let status = if failed == 0 {
        "completed"
    } else if failed == steps.len() {
        "failed"
    } else {
        "partial"
    };
    let steps: Vec<Document> = steps
        .iter()
        .map(|s| doc! { "label": &s.label, "ok": s.ok, "detail": &s.detail })
        .collect();
    let now = crate::util::now_ms();
    let mut run = doc! {
        "orgId": org, "workflow": workflow, "name": name, "trigger": trigger, "status": status,
        "steps": steps, "startedAt": started, "finishedAt": now,
    };
    crate::runs::complete(&mut run);
    match db.collection::<Document>(RUNS).insert_one(run).await {
        Ok(done) => crate::runs::logged(&done.inserted_id),
        Err(e) => tracing::warn!(error = %e, "could not log a run"),
    }
}

/// What the organization calls itself.
pub async fn business(records: &Records, org: &str) -> ApiResult<String> {
    let d = records
        .db
        .collection::<Document>(portal_engine::tenancy::ORGS)
        .find_one(doc! { "_id": org })
        .await?;
    let name = d.and_then(|d| d.get_str("name").ok().map(str::to_owned));
    Ok(name.unwrap_or_else(|| org.to_owned()))
}

/// The address of whoever acts, for an email field; nothing for an AI client (`mcp@marketing`).
pub fn address(by: &str) -> Value {
    if portal_engine::values::is_email(by) {
        Value::String(by.to_owned())
    } else {
        Value::Null
    }
}

pub fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_owned()
}

pub fn opt(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
}
