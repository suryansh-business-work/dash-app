//! The Admin API (under /api, behind the engine's write guard). Reads need a member of the organization; every write
//! needs an organization owner or admin (or a platform admin), as the pages that call them do.

use crate::Admin;
use crate::access::Rank;
use crate::access_requests;
use crate::activity;
use crate::approvals::{self, Decision, Refusal};
use crate::awards;
use crate::categories;
use crate::email;
use crate::email_reports;
use crate::health;
use crate::identity;
use crate::live;
use crate::locations;
use crate::onboarding;
use crate::partners;
use crate::people::{self, Caller};
use crate::people_routes;
use crate::plans;
use crate::roles;
use crate::settings;
use crate::waitlist;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::values::{FieldErrors, civil_from_days};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub type Ext = Extension<Arc<Admin>>;

pub fn router(ext: Arc<Admin>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/approvals", post(raise_approval))
        .route("/o/{org}/admin/approvals/{id}/decide", post(decide))
        .route("/o/{org}/admin/approvals/{id}/withdraw", post(withdraw))
        .route(
            "/o/{org}/admin/approvals/{id}/cancel-access",
            post(cancel_access),
        )
        .route(
            "/o/{org}/admin/settings/branding",
            get(get_branding).put(put_branding),
        )
        .route("/o/{org}/admin/settings/app", get(get_app).put(put_app))
        .route("/o/{org}/admin/categories", post(create_category))
        .route(
            "/o/{org}/admin/categories/{id}",
            put(update_category).delete(delete_category),
        )
        .route("/o/{org}/admin/categories/{id}/lock", put(lock_category))
        .route("/o/{org}/admin/email-validations", post(check_email))
        .route(
            "/o/{org}/admin/email-validations/{id}/revalidate",
            post(revalidate_email),
        )
        .merge(people_routes::router())
        .merge(roles::router())
        .merge(email_reports::router())
        .merge(locations::router())
        .merge(awards::router())
        .merge(activity::router())
        .merge(health::router())
        .merge(live::router())
        .merge(partners::router())
        .merge(onboarding::router())
        .merge(identity::router())
        .merge(plans::router())
        .merge(waitlist::router())
        .layer(Extension(ext))
}

// ---- Helpers ----

fn since_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Now as RFC 3339 (UTC, whole seconds).
pub fn now_rfc3339() -> String {
    now_rfc3339_in(0)
}

/// The moment `ahead` seconds from now, as RFC 3339.
pub fn now_rfc3339_in(ahead: i64) -> String {
    let secs = since_epoch() + u64::try_from(ahead).unwrap_or(0);
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rest = secs % 86_400;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        civil_from_days(days),
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

pub fn today() -> String {
    civil_from_days(i64::try_from(since_epoch() / 86_400).unwrap_or(0))
}

/// The signed-in member's email (any role).
pub async fn member(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    Ok(state.org(headers, org).await?.0.email)
}

/// The signed-in person's email, if they may manage the organization (owner, admin or platform admin).
pub async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, access) = state.org(headers, org).await?;
    if limited(&user, &access) {
        return Err(manager_only());
    }
    Ok(user.email)
}

pub fn manager_only() -> ApiError {
    ApiError::forbidden("Only organization owners and admins can do this.")
}

pub fn invalid(fields: FieldErrors) -> ApiError {
    ApiError::invalid(fields)
}

pub fn one(key: &str, message: &str) -> ApiError {
    let mut e = FieldErrors::new();
    e.insert(key.into(), message.into());
    invalid(e)
}

pub fn conflict_of(current: &RecordView) -> ApiError {
    ApiError::conflict(current.json())
}

pub async fn live(records: &Records, org: &str, module: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, module, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("That record no longer exists."))
}

/// Writes `set` over the current values at `version`.
pub async fn save(
    records: &Records,
    org: &str,
    module: &str,
    current: &RecordView,
    set: Map<String, Value>,
    version: i64,
    email: &str,
) -> ApiResult<RecordView> {
    let mut values = current.values.clone();
    values.extend(set);
    match records
        .update(
            org,
            module,
            &current.id,
            &values,
            version,
            &Actor::person(email),
        )
        .await?
    {
        Outcome::Done(v) => Ok(v),
        Outcome::Conflict(c) => Err(conflict_of(&c)),
        Outcome::NotFound => Err(ApiError::not_found("That record no longer exists.")),
    }
}

pub async fn answer(
    records: &Records,
    org: &str,
    module: &str,
    view: RecordView,
) -> ApiResult<Value> {
    let m = records.module(module)?;
    let mut views = [view];
    records.with_refs(org, m, &mut views).await?;
    Ok(views[0].json())
}

#[derive(Deserialize)]
pub struct Versioned {
    pub version: Option<i64>,
    pub reason: Option<String>,
}

#[derive(Deserialize)]
pub struct RecordInput {
    pub values: Map<String, Value>,
    pub version: Option<i64>,
    pub reason: Option<String>,
}

// ---- Approvals ----

/// A new request. It starts pending, asked by `by`, and undecided, whatever is sent. Asking for access goes through
/// [`people::ask_portals`], which knows what the person has.
pub async fn raise(
    records: &Records,
    org: &str,
    by: &str,
    input: &Map<String, Value>,
) -> ApiResult<RecordView> {
    let mut values: Map<String, Value> = [
        "title",
        "type",
        "sourcePortal",
        "summary",
        "details",
        "subjectName",
        "subjectEmail",
        "dueDate",
        "attachment",
    ]
    .iter()
    .filter_map(|k| input.get(*k).map(|v| ((*k).to_owned(), v.clone())))
    .collect();
    let portal = str_of(&values, "sourcePortal");
    if !portal.is_empty() && !catalog().ids().iter().any(|p| p == portal) {
        return Err(one("sourcePortal", "Choose a portal from the list."));
    }
    values.insert("status".into(), json!("pending"));
    values.insert("requestedBy".into(), json!(people::address(by)));
    records
        .create(org, "approvals", &values, None, &Actor::person(by))
        .await
}

async fn raise_approval(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<RecordInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = member(&state, &headers, &org).await?;
    let view = raise(&state.records, &org, &email, &input.values).await?;
    Ok((
        StatusCode::CREATED,
        Json(answer(&state.records, &org, "approvals", view).await?),
    ))
}

#[derive(Deserialize)]
struct DecideInput {
    decision: String,
    notes: Option<String>,
    version: i64,
}

/// Approves or denies a request. Approving a request for portals also asks for that change of access, under the
/// reviewer's name and the same rules as on the Members page; when those refuse it, nothing is decided. So does a
/// request of another portal that names a change of access, on its day ([`access_requests`]).
pub async fn settle(
    records: &Records,
    org: &str,
    who: &Caller,
    id: &str,
    decision: &str,
    notes: Option<&str>,
    version: Option<i64>,
) -> ApiResult<RecordView> {
    who.must_manage()?;
    let decision = Decision::parse(decision)
        .ok_or_else(|| ApiError::bad_request("Decide approve or deny."))?;
    let current = live(records, org, "approvals", id).await?;
    let version = version.unwrap_or(current.version);
    let reviewer = people::address(&who.email);
    let mut set = approvals::decide(&current.values, &reviewer, decision, notes, &now_rfc3339())
        .map_err(|r| match r {
            Refusal::AlreadyReviewed => ApiError::new(StatusCode::CONFLICT, r.message()),
            Refusal::OwnRequest => ApiError::forbidden(r.message()),
            Refusal::NotesTooLong => one("reviewNotes", r.message()),
        })?;
    if current.version != version {
        return Err(conflict_of(&current));
    }
    if str_of(&current.values, "requestedBy").is_empty() {
        set.insert(
            "requestedBy".into(),
            json!(people::address(&current.created_by)),
        );
    }
    let access = access_requests::has(&current);
    if access && str_of(&current.values, "subjectEmail") == reviewer {
        return Err(ApiError::forbidden(
            "This request is about your own access. Another owner or admin has to decide it.",
        ));
    }
    let access = access && decision == Decision::Approve;
    if access {
        set.extend(access_requests::approve(records, org, who, &current).await?);
    } else if decision == Decision::Approve {
        people::grant_portals(records, org, who, &current).await?;
    }
    let saved = save(
        records,
        org,
        "approvals",
        &current,
        set,
        version,
        &who.email,
    )
    .await?;
    if !access {
        return Ok(saved);
    }
    // It is approved now, whatever happens next: what does not work out at once is tried again by the schedule.
    access_requests::run(records, org, &saved).await.ok();
    live(records, org, "approvals", id).await
}

#[derive(Deserialize)]
struct WhyInput {
    reason: String,
}

async fn cancel_access(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<WhyInput>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let records = &state.records;
    let view = access_requests::cancel(records, &org, &who, &id, &input.reason).await?;
    Ok(Json(answer(records, &org, "approvals", view).await?))
}

async fn decide(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<DecideInput>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let records = &state.records;
    let view = settle(
        records,
        &org,
        &who,
        &id,
        &input.decision,
        input.notes.as_deref(),
        Some(input.version),
    )
    .await?;
    Ok(Json(answer(records, &org, "approvals", view).await?))
}

/// Takes back a request that still waits. Only the person who made it can.
pub async fn take_back(
    records: &Records,
    org: &str,
    who: &Caller,
    id: &str,
    version: Option<i64>,
) -> ApiResult<RecordView> {
    let gone = || ApiError::not_found("You have no such request.");
    let current = live(records, org, "approvals", id)
        .await
        .map_err(|_| gone())?;
    let asked_by = match str_of(&current.values, "requestedBy") {
        "" => people::address(&current.created_by),
        email => email.to_lowercase(),
    };
    if asked_by != people::address(&who.email) {
        return Err(if who.rank.manages() {
            ApiError::forbidden("Only the person who asked can take a request back.")
        } else {
            gone()
        });
    }
    if !["", "pending"].contains(&str_of(&current.values, "status")) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This request is not waiting any more.",
        ));
    }
    let set = Map::from_iter([("status".to_owned(), json!("withdrawn"))]);
    let version = version.unwrap_or(current.version);
    save(
        records,
        org,
        "approvals",
        &current,
        set,
        version,
        &who.email,
    )
    .await
}

async fn withdraw(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<Versioned>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let records = &state.records;
    let view = take_back(records, &org, &who, &id, input.version).await?;
    Ok(Json(answer(records, &org, "approvals", view).await?))
}

// ---- Settings ----

/// The record of `module` whose `field` is `value` (the settings record of its kind).
pub async fn settings_record(
    records: &Records,
    org: &str,
    module: &str,
    field: &str,
    value: &str,
) -> ApiResult<Option<RecordView>> {
    let mut m = Map::new();
    m.insert(field.into(), json!(value));
    Ok(records.all(org, module, &m).await?.into_iter().next())
}

#[derive(Deserialize)]
struct SettingsInput {
    values: Map<String, Value>,
    /// The version the page edited; absent when it created the record.
    version: Option<i64>,
}

/// Saves the organization's brand; values left out stay as they are.
pub async fn save_branding(
    records: &Records,
    org: &str,
    by: &str,
    mut values: Map<String, Value>,
    version: Option<i64>,
) -> ApiResult<RecordView> {
    let mut errors = settings::check_branding(&values);
    if let Some(tokens) = values.get("tokens") {
        match settings::clean_tokens(tokens) {
            Ok(tokens) => drop(values.insert("tokens".into(), tokens)),
            Err(m) => drop(errors.insert("tokens".into(), m)),
        }
    }
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    values.insert("key".into(), json!("default"));
    let existing = settings_record(records, org, "branding", "key", "default").await?;
    let saved = upsert(records, org, "branding", existing, values, version, by).await?;
    // It is saved. If telling fails (the error is in the log), the portals hear of it with the next save or when they
    // start.
    let _ = crate::brand::tell(records, org).await;
    Ok(saved)
}

/// What to look at in a saved brand: colours that are hard to read, pictures the portals cannot show.
pub fn brand_warnings(values: &Map<String, Value>) -> Vec<String> {
    let mut out = settings::hard_to_read(values);
    out.extend(crate::brand::too_large(values));
    out
}

/// Saves the app settings; values left out stay as they are.
pub async fn save_app(
    records: &Records,
    org: &str,
    by: &str,
    mut values: Map<String, Value>,
    version: Option<i64>,
) -> ApiResult<RecordView> {
    let errors = settings::check_app(&values, &catalog().ids());
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    values.insert("key".into(), json!("default"));
    values
        .entry("name")
        .or_insert_with(|| json!("App settings"));
    let existing = settings_record(records, org, "app-settings", "key", "default").await?;
    upsert(records, org, "app-settings", existing, values, version, by).await
}

/// Creates the settings record, or writes over it (at the page's version).
async fn upsert(
    records: &Records,
    org: &str,
    module: &str,
    existing: Option<RecordView>,
    values: Map<String, Value>,
    version: Option<i64>,
    email: &str,
) -> ApiResult<RecordView> {
    match existing {
        Some(current) => {
            let version = version.unwrap_or(current.version);
            save(records, org, module, &current, values, version, email).await
        }
        None => {
            records
                .create(org, module, &values, None, &Actor::person(email))
                .await
        }
    }
}

fn settings_answer(record: Option<&RecordView>) -> Value {
    json!({ "record": record.map(RecordView::json) })
}

/// The brand with what is hard to read in it.
fn branding_answer(record: Option<&RecordView>) -> Value {
    let mut out = settings_answer(record);
    out["warnings"] = json!(record.map_or_else(Vec::new, |r| brand_warnings(&r.values)));
    out
}

async fn get_branding(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let r = settings_record(&state.records, &org, "branding", "key", "default").await?;
    Ok(Json(branding_answer(r.as_ref())))
}

async fn put_branding(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SettingsInput>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    let view = save_branding(&state.records, &org, &email, input.values, input.version).await?;
    Ok(Json(branding_answer(Some(&view))))
}

async fn get_app(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let r = settings_record(&state.records, &org, "app-settings", "key", "default").await?;
    let mut out = settings_answer(r.as_ref());
    out["presets"] = json!({ "date": settings::DATE_PRESETS, "time": settings::TIME_PRESETS });
    out["defaults"] = json!({ "minSignupAge": settings::DEFAULT_AGE });
    Ok(Json(out))
}

async fn put_app(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SettingsInput>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    let view = save_app(&state.records, &org, &email, input.values, input.version).await?;
    Ok(Json(settings_answer(Some(&view))))
}

// ---- Categories ----

#[derive(Deserialize)]
struct CategoryInput {
    values: Map<String, Value>,
    version: Option<i64>,
}

pub fn str_of<'a>(v: &'a Map<String, Value>, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("").trim()
}

/// Field checks and the sibling-name rule; the parent is checked by the caller.
async fn check_category(
    records: &Records,
    org: &str,
    values: &Map<String, Value>,
    parent: Option<&str>,
    except: Option<&str>,
) -> ApiResult<String> {
    let name = str_of(values, "name");
    let mut errors = categories::check_fields(
        name,
        str_of(values, "description"),
        str_of(values, "icon"),
        values.get("sortOrder").and_then(Value::as_f64),
    );
    if let Some(m) = categories::icon_problem(str_of(values, "iconDark")) {
        errors.insert("iconDark".into(), m);
    }
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    let slug = categories::slugify(name);
    let clash = records
        .all(org, "categories", &Map::new())
        .await?
        .into_iter()
        .any(|c| {
            Some(c.id.as_str()) != except
                && c.values.get("parent").and_then(Value::as_str) == parent
                && categories::slugify(str_of(&c.values, "name")) == slug
        });
    if clash {
        return Err(one("name", "A sibling with that name already exists"));
    }
    Ok(slug)
}

/// A new category; the level decides what may be its parent.
pub async fn add_category(
    records: &Records,
    org: &str,
    by: &str,
    mut values: Map<String, Value>,
) -> ApiResult<RecordView> {
    let level = str_of(&values, "level").to_owned();
    let parent_id = Some(str_of(&values, "parent").to_owned()).filter(|s| !s.is_empty());
    let parent_level = match &parent_id {
        Some(id) => {
            let p = records
                .get(org, "categories", id)
                .await?
                .filter(|r| r.deleted_at.is_none())
                .ok_or_else(|| one("parent", "Choose an existing category."))?;
            Some(str_of(&p.values, "level").to_owned())
        }
        None => None,
    };
    categories::check_parent(&level, parent_level.as_deref()).map_err(|m| one("parent", &m))?;
    let slug = check_category(records, org, &values, parent_id.as_deref(), None).await?;
    values.insert("slug".into(), json!(slug));
    values.insert("parent".into(), json!(parent_id));
    values.insert("locked".into(), json!(false));
    records
        .create(org, "categories", &values, None, &Actor::person(by))
        .await
}

async fn create_category(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<CategoryInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = manager(&state, &headers, &org).await?;
    let view = add_category(&state.records, &org, &email, input.values).await?;
    Ok((
        StatusCode::CREATED,
        Json(answer(&state.records, &org, "categories", view).await?),
    ))
}

fn locked(category: &RecordView) -> bool {
    category.values.get("locked").and_then(Value::as_bool) == Some(true)
}

/// Locks a category the organization cannot do without, or unlocks it. Only an owner may.
pub async fn set_locked(
    records: &Records,
    org: &str,
    who: &Caller,
    id: &str,
    lock: bool,
    version: Option<i64>,
) -> ApiResult<RecordView> {
    if !matches!(who.rank, Rank::Owner | Rank::Platform) {
        return Err(ApiError::forbidden(
            "Only an owner can lock or unlock a category.",
        ));
    }
    let current = live(records, org, "categories", id).await?;
    let set = Map::from_iter([("locked".to_owned(), json!(lock))]);
    let version = version.unwrap_or(current.version);
    save(
        records,
        org,
        "categories",
        &current,
        set,
        version,
        &who.email,
    )
    .await
}

#[derive(Deserialize)]
struct LockInput {
    locked: bool,
    version: i64,
}

async fn lock_category(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<LockInput>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let records = &state.records;
    let view = set_locked(records, &org, &who, &id, input.locked, Some(input.version)).await?;
    Ok(Json(answer(records, &org, "categories", view).await?))
}

/// Changes a category. The level and the parent stay as created: moving a branch would break the levels under it.
pub async fn edit_category(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    mut set: Map<String, Value>,
    version: Option<i64>,
) -> ApiResult<RecordView> {
    let current = live(records, org, "categories", id).await?;
    for fixed in ["level", "parent", "locked"] {
        set.remove(fixed);
    }
    if locked(&current) {
        let same = |k: &str| set.get(k).is_none_or(|v| Some(v) == current.values.get(k));
        if !same("name") || !same("active") {
            return Err(ApiError::forbidden(
                "This category is locked: it cannot be renamed or hidden. An owner can unlock it.",
            ));
        }
    }
    let mut merged = current.values.clone();
    merged.extend(set.clone());
    let parent = Some(str_of(&current.values, "parent")).filter(|p| !p.is_empty());
    let slug = check_category(records, org, &merged, parent, Some(id)).await?;
    set.insert("slug".into(), json!(slug));
    let version = version.unwrap_or(current.version);
    save(records, org, "categories", &current, set, version, by).await
}

async fn update_category(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<CategoryInput>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    let records = &state.records;
    let view = edit_category(records, &org, &email, &id, input.values, input.version).await?;
    Ok(Json(answer(records, &org, "categories", view).await?))
}

/// Deletes a category and everything under it (soft: each can be restored). Answers how many went.
pub async fn remove_category(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    version: Option<i64>,
) -> ApiResult<usize> {
    let root = live(records, org, "categories", id).await?;
    if version.is_some_and(|v| v != root.version) {
        return Err(conflict_of(&root));
    }
    let all = records.all(org, "categories", &Map::new()).await?;
    let nodes: Vec<(String, Option<String>)> = all
        .iter()
        .map(|c| {
            (
                c.id.clone(),
                c.values
                    .get("parent")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            )
        })
        .collect();
    let under = categories::descendants(&nodes, id);
    let kept = all
        .iter()
        .find(|c| locked(c) && (c.id == id || under.contains(&c.id)));
    if let Some(c) = kept {
        return Err(ApiError::forbidden(format!(
            "“{}” is locked, so it cannot be deleted. An owner can unlock it.",
            str_of(&c.values, "name")
        )));
    }
    let actor = Actor::person(by);
    for child in &under {
        records
            .set_deleted(org, "categories", child, true, None, &actor)
            .await?;
    }
    match records
        .set_deleted(org, "categories", id, true, Some(root.version), &actor)
        .await?
    {
        Outcome::Done(_) => Ok(under.len() + 1),
        Outcome::Conflict(c) => Err(conflict_of(&c)),
        Outcome::NotFound => Err(ApiError::not_found("That record no longer exists.")),
    }
}

async fn delete_category(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<Versioned>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    let deleted = remove_category(&state.records, &org, &email, &id, q.version).await?;
    Ok(Json(json!({ "deleted": deleted })))
}

// ---- Email validations ----

#[derive(Deserialize)]
struct CheckInput {
    email: String,
    portal: Option<String>,
}

fn validation_answer(view: &RecordView) -> Value {
    let f = email::flags_of(&view.values);
    let checks: Vec<Value> = email::checks_of(&f)
        .into_iter()
        .map(|(key, passed)| json!({ "key": key, "passed": passed }))
        .collect();
    json!({ "record": view.json(), "checks": checks })
}

async fn run_check(
    ext: &Admin,
    records: &Records,
    org: &str,
    raw: &str,
    portal: &str,
    by: &str,
    from: Option<&str>,
) -> ApiResult<Value> {
    let (address, flags) = email::check(ext.verifier.as_ref(), raw).await;
    let values = email::record_values(&address, &flags, portal, &people::address(by), from);
    let view = records
        .create(org, "email-validations", &values, None, &Actor::person(by))
        .await?;
    Ok(validation_answer(&view))
}

/// Checks an address and keeps the result; `portal` is where it was asked.
pub async fn new_check(
    ext: &Admin,
    records: &Records,
    org: &str,
    by: &str,
    address: &str,
    portal: Option<&str>,
) -> ApiResult<Value> {
    let address = address.trim();
    if address.is_empty() {
        return Err(one("email", "Enter an email address"));
    }
    if !email::is_email_address(&address.to_lowercase()) {
        return Err(one("email", "Enter a valid email address"));
    }
    let portal = portal
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .unwrap_or("admin");
    if !catalog().ids().iter().any(|p| p == portal) {
        return Err(ApiError::forbidden(
            "You cannot validate emails from this console",
        ));
    }
    run_check(ext, records, org, address, portal, by, None).await
}

async fn check_email(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<CheckInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = manager(&state, &headers, &org).await?;
    let portal = input.portal.as_deref();
    let out = new_check(&ext, &state.records, &org, &email, &input.email, portal).await?;
    Ok((StatusCode::CREATED, Json(out)))
}

async fn revalidate_email(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = manager(&state, &headers, &org).await?;
    let previous = state
        .records
        .get(&org, "email-validations", &id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found("That validation no longer exists"))?;
    let address = str_of(&previous.values, "email").to_owned();
    let out = run_check(
        &ext,
        &state.records,
        &org,
        &address,
        "admin",
        &email,
        Some(&id),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(out)))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn now_is_rfc3339() {
        let now = now_rfc3339();
        assert_eq!(now.len(), 20);
        assert!(now.ends_with('Z'));
        assert!(portal_engine::values::parse_date(&now[..10]).is_some());
        assert_eq!(today(), now[..10]);
    }
}
