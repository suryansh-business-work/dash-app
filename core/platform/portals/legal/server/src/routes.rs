//! The Legal API (under /api, behind the engine's write guard). These routes do what a plain record write cannot:
//! hand out reference numbers, keep every superseded wording of a document or policy, lock a record once it is
//! signed, record acceptances once per wording, and close grievances and appeals with who did it and when. Each
//! route is a thin door to a function the MCP tools (`tools.rs`) and the public pages (`intake.rs`) call too.

use crate::mail::Letter;
use crate::rules::{
    self, AcceptanceInput, AppealInput, CleanAcceptance, ContractInput, DocumentInput,
    GrievanceInput, OfficerInput, PolicyInput, Wording, text,
};
use crate::{Legal, apikeys, compliance, copies, reports, settings, signing, types, work};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use mongodb::bson::doc;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited};
use portal_engine::mcp::schemars;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// The routes; the extension itself holds no state.
pub fn router(_ext: Arc<Legal>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/legal/documents", post(create_document))
        .route("/o/{org}/legal/documents/{id}", put(edit_document))
        .route("/o/{org}/legal/documents/{id}/active", post(set_active))
        .route("/o/{org}/legal/documents/{id}/clone", post(clone_document))
        .route(
            "/o/{org}/legal/documents/{id}/versions",
            get(document_versions),
        )
        .route("/o/{org}/legal/contracts", post(create_contract))
        .route("/o/{org}/legal/contracts/{id}", put(edit_contract))
        .route(
            "/o/{org}/legal/contracts/{id}/archive",
            post(archive_contract),
        )
        .route("/o/{org}/legal/delete/{module}/{id}", delete(delete_record))
        .route("/o/{org}/legal/policies", post(create_policy))
        .route("/o/{org}/legal/policies/{id}", put(edit_policy))
        .route(
            "/o/{org}/legal/policies/{id}/versions",
            get(policy_versions),
        )
        .route("/o/{org}/legal/policies/{id}/reach", get(reach))
        .route("/o/{org}/legal/policies/{id}/notify", post(notify))
        .route("/o/{org}/legal/acceptances", post(accept))
        .route(
            "/o/{org}/legal/acceptances/{id}/detail",
            get(acceptance_detail),
        )
        .route(
            "/o/{org}/legal/grievance-officer",
            get(officer).put(save_officer),
        )
        .route("/o/{org}/legal/grievances", post(create_grievance))
        .route(
            "/o/{org}/legal/grievances/{id}/status",
            post(grievance_status),
        )
        .route(
            "/o/{org}/legal/content-check",
            post(crate::content_check::staff),
        )
        .route("/o/{org}/legal/appeals", post(create_appeal))
        .route("/o/{org}/legal/appeals/{id}/decide", post(decide))
        .route(
            "/o/{org}/legal/settings",
            get(settings::get).put(settings::put),
        )
        .route("/o/{org}/legal/types", get(types::show))
        .merge(apikeys::router())
        .merge(reports::router())
        .merge(signing::router())
        .merge(copies::router())
        .merge(work::router())
        .merge(compliance::router())
        .merge(crate::groups::router())
}

pub const MANAGERS_ONLY: &str = "Only owners and admins of the organization can do this";
pub const DOCUMENT_LOCKED: &str = "This document is signed and can no longer be edited.";
pub const CONTRACT_LOCKED: &str = "This contract is signed and can no longer be edited.";
pub const OUT_FOR_SIGNATURE: &str =
    "This is out for signature. Stop the signing first to change it.";
pub const SLUG_TAKEN: &str = "A policy with this slug already exists";
pub const POLICY_NOT_FOUND: &str = "Policy not found";
pub const ALREADY_DECIDED: &str = "This appeal has already been decided";
pub const ALREADY_NOTIFIED: &str =
    "Everyone who accepted this policy has already been told about this wording";
pub const ALREADY_APPEALED: &str = "You already have an appeal about this waiting for a decision";

pub fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

pub fn clash(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, message)
}

pub fn field_error(key: &str, message: &str) -> ApiError {
    ApiError::invalid([(key.to_owned(), message.to_owned())].into_iter().collect())
}

/// The signed-in member's email.
pub async fn viewer(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, _) = state.org(headers, org).await?;
    Ok(user.email)
}

/// The signed-in owner's or admin's email; plain members are refused.
pub async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, access) = state.org(headers, org).await?;
    if limited(&user, &access) {
        return Err(ApiError::forbidden(MANAGERS_ONLY));
    }
    Ok(user.email)
}

/// What one record of a module is called in messages.
fn name_of(module: &str) -> &'static str {
    match module {
        "documents" => "Document",
        "contracts" => "Contract",
        "policies" => "Policy",
        "grievances" => "Grievance",
        "appeals" => "Appeal",
        "acceptances" => "Acceptance",
        "reports" => "Report",
        "templates" => "Template",
        "paper-groups" => "Group",
        "signature-requests" => "Signature request",
        _ => "Request",
    }
}

pub async fn find(records: &Records, org: &str, module: &str, id: &str) -> ApiResult<RecordView> {
    records
        .get(org, module, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found(format!("{} not found", name_of(module))))
}

/// The one record of a module that keeps only one (the grievance officer, the settings).
pub async fn find_one(records: &Records, org: &str, module: &str) -> ApiResult<Option<RecordView>> {
    let all = records.all(org, module, &Map::new()).await?;
    Ok(all.into_iter().next())
}

/// Every live record of `module` whose `field` is `value`.
pub async fn having(
    records: &Records,
    org: &str,
    module: &str,
    field: &str,
    value: &str,
) -> ApiResult<Vec<RecordView>> {
    let matching = Map::from_iter([(field.to_owned(), json!(value))]);
    records.all(org, module, &matching).await
}

/// Writes `set` over the record's current values, refusing when someone else saved it since `version` was read.
pub async fn save(
    records: &Records,
    org: &str,
    module: &str,
    current: &RecordView,
    set: Map<String, Value>,
    version: Option<i64>,
    email: &str,
) -> ApiResult<RecordView> {
    let mut values = current.values.clone();
    values.extend(set);
    let version = version.unwrap_or(current.version);
    let actor = Actor::person(email);
    match records
        .update(org, module, &current.id, &values, version, &actor)
        .await?
    {
        Outcome::Done(v) => Ok(v),
        Outcome::Conflict(now) => Err(ApiError::conflict(now.json())),
        Outcome::NotFound => Err(ApiError::not_found("That record no longer exists.")),
    }
}

/// The highest reference handed out in `module` (deleted records included, so a number is never reused).
async fn last_number(
    records: &Records,
    org: &str,
    module: &str,
    field: &str,
    prefix: &str,
) -> ApiResult<Option<String>> {
    let path = format!("values.{field}");
    let found = records
        .coll(module)
        .find_one(doc! { "orgId": org, &path: { "$regex": format!("^{prefix}-[0-9]+$") } })
        .sort(doc! { &path: -1 })
        .await?;
    Ok(found
        .as_ref()
        .and_then(|d| d.get_document("values").ok())
        .and_then(|v| v.get_str(field).ok())
        .map(str::to_owned))
}

/// Creates a record with the next reference number of its module, trying again when two people took the same one.
pub async fn create_numbered(
    records: &Records,
    org: &str,
    module: &str,
    mut values: Map<String, Value>,
    email: &str,
) -> ApiResult<RecordView> {
    let (field, prefix) = match module {
        "documents" => ("documentNo", "DOC"),
        "contracts" => ("contractNo", "CTR"),
        "policies" => ("policyNo", "POL"),
        "grievances" => ("grievanceNo", "GRV"),
        "appeals" => ("appealNo", "APL"),
        "reports" => ("reportNo", "RPT"),
        _ => ("requestNo", "REQ"),
    };
    let mut tries = 0;
    loop {
        let last = last_number(records, org, module, field, prefix).await?;
        let number = rules::next_number(prefix, last.as_deref());
        values.insert(field.into(), json!(number));
        match records
            .create(org, module, &values, None, &Actor::person(email))
            .await
        {
            Err(e) if tries < 4 && taken(&e, field) => tries += 1,
            other => return other,
        }
    }
}

fn taken(e: &ApiError, field: &str) -> bool {
    e.status == StatusCode::UNPROCESSABLE_ENTITY
        && e.extra
            .as_ref()
            .and_then(|(_, v)| v.get(field))
            .and_then(Value::as_str)
            .is_some_and(|m| m.contains("already uses"))
}

/// Keeps at most [`rules::MAX_VERSIONS`] versions of a record: the oldest beyond that are deleted.
async fn trim_versions(
    records: &Records,
    org: &str,
    module: &str,
    link: &str,
    id: &str,
    email: &str,
) -> ApiResult<()> {
    let all = having(records, org, module, link, id).await?;
    let extra = all.len().saturating_sub(rules::MAX_VERSIONS);
    for old in all.iter().take(extra) {
        records
            .set_deleted(org, module, &old.id, true, None, &Actor::person(email))
            .await?;
    }
    Ok(())
}

pub fn count(values: &Map<String, Value>, key: &str) -> i64 {
    values
        .get(key)
        .and_then(Value::as_f64)
        .map_or(0, |n| n as i64)
}

/// A record's wording exactly as stored, spaces included.
pub fn wording(values: &Map<String, Value>) -> &str {
    values
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

pub fn is_signed(r: &RecordView) -> bool {
    text(&r.values, "signingStatus").as_deref() == Some("signed")
}

/// Refuses to change what someone has signed or has been asked to sign.
pub fn editable(r: &RecordView, locked: &str) -> ApiResult<()> {
    if is_signed(r) {
        return Err(refuse(locked));
    }
    if rules::signatories_of(&r.values).is_empty() {
        Ok(())
    } else {
        Err(refuse(OUT_FOR_SIGNATURE))
    }
}

fn created(r: &RecordView) -> (StatusCode, Json<Value>) {
    (StatusCode::CREATED, Json(r.json()))
}

// ---- Documents ----

pub async fn new_document(
    records: &Records,
    org: &str,
    by: &str,
    input: &DocumentInput,
) -> ApiResult<RecordView> {
    let categories = records.choices(org, "documents", "category");
    let values = rules::check_new_document(input, &categories).map_err(ApiError::invalid)?;
    unsigned_document(records, org, by, values).await
}

/// Who changed a document last, and when: columns of its list.
fn edited(by: &str) -> Map<String, Value> {
    Map::from_iter([
        ("editedBy".to_owned(), json!(by)),
        ("editedAt".to_owned(), json!(rules::now_rfc3339())),
    ])
}

async fn unsigned_document(
    records: &Records,
    org: &str,
    by: &str,
    mut values: Map<String, Value>,
) -> ApiResult<RecordView> {
    values.insert("active".into(), json!(true));
    values.insert("signingStatus".into(), json!("unsigned"));
    values.insert("versionCount".into(), json!(0));
    values.extend(edited(by));
    create_numbered(records, org, "documents", values, by).await
}

async fn create_document(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<DocumentInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = viewer(&state, &headers, &org).await?;
    let doc = new_document(&state.records, &org, &email, &input).await?;
    Ok(created(&doc))
}

/// An edit of a document's wording keeps what it replaced as a version; a signed document cannot change.
pub async fn change_document(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    input: &DocumentInput,
) -> ApiResult<RecordView> {
    let current = find(records, org, "documents", id).await?;
    editable(&current, DOCUMENT_LOCKED)?;
    let categories = records.choices(org, "documents", "category");
    let mut set = rules::check_document_edit(input, &categories).map_err(ApiError::invalid)?;
    let before = rules::document_snapshot(&current.values);
    let mut after = current.values.clone();
    after.extend(set.clone());
    let changed = before != rules::document_snapshot(&after);
    let edits = json!(count(&current.values, "versionCount") + 1);
    if changed {
        set.insert("versionCount".into(), edits.clone());
        set.extend(edited(by));
    }
    let saved = save(records, org, "documents", &current, set, input.version, by).await?;
    if changed {
        let mut version = before;
        version.insert("document".into(), json!(id));
        version.insert("versionNo".into(), edits);
        version.insert("editedBy".into(), json!(by));
        let module = "document-versions";
        records
            .create(org, module, &version, None, &Actor::person(by))
            .await?;
        trim_versions(records, org, module, "document", id, by).await?;
        signing::tell_readers(records, org, "documents", &saved).await?;
    }
    Ok(saved)
}

async fn edit_document(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<DocumentInput>,
) -> ApiResult<Json<Value>> {
    let email = viewer(&state, &headers, &org).await?;
    let saved = change_document(&state.records, &org, &email, &id, &input).await?;
    Ok(Json(saved.json()))
}

#[derive(Deserialize)]
struct ActiveInput {
    active: bool,
    version: Option<i64>,
}

async fn set_active(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ActiveInput>,
) -> ApiResult<Json<Value>> {
    let email = viewer(&state, &headers, &org).await?;
    let records = &state.records;
    let current = find(records, &org, "documents", &id).await?;
    let mut set = edited(&email);
    set.insert("active".into(), json!(input.active));
    let version = input.version;
    let saved = save(records, &org, "documents", &current, set, version, &email).await?;
    Ok(Json(saved.json()))
}

#[derive(Deserialize)]
struct VersionQuery {
    version: Option<i64>,
}

/// Deletes a document, contract, policy or template (soft, like every record): any member one nobody relies on
/// yet, only an owner or admin a signed one, a published policy or a template. People asked to sign or accept it
/// can no longer; acceptances of a policy stay.
async fn delete_record(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
    Query(q): Query<VersionQuery>,
) -> ApiResult<StatusCode> {
    let email = viewer(&state, &headers, &org).await?;
    let current = deletable(&state.records, &org, &module, &id).await?;
    let published = text(&current.values, "status").as_deref() == Some("published");
    if is_signed(&current) || published || module == "templates" {
        manager(&state, &headers, &org).await?;
    }
    remove(&state.records, &org, &email, &module, &current, q.version).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn deletable(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
) -> ApiResult<RecordView> {
    if !["documents", "contracts", "policies", "templates"].contains(&module) {
        return Err(ApiError::not_found("This kind of record is kept"));
    }
    find(records, org, module, id).await
}

pub async fn remove(
    records: &Records,
    org: &str,
    by: &str,
    module: &str,
    current: &RecordView,
    version: Option<i64>,
) -> ApiResult<()> {
    let version = Some(version.unwrap_or(current.version));
    let gone = records
        .set_deleted(org, module, &current.id, true, version, &Actor::person(by))
        .await?;
    match gone {
        Outcome::Done(_) => signing::withdraw(records, org, by, module, &current.id).await,
        Outcome::NotFound => Err(ApiError::not_found("That record no longer exists.")),
        Outcome::Conflict(_) => Err(clash(format!(
            "Someone else changed this {}. Reload it and try again.",
            name_of(module).to_lowercase()
        ))),
    }
}

/// A new, unsigned document with the same wording, under its own number and without the history.
pub async fn copy_document(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
) -> ApiResult<RecordView> {
    let source = find(records, org, "documents", id).await?;
    unsigned_document(records, org, by, rules::clone_values(&source.values)).await
}

async fn clone_document(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = viewer(&state, &headers, &org).await?;
    let doc = copy_document(&state.records, &org, &email, &id).await?;
    Ok(created(&doc))
}

/// The document's earlier wordings, newest first.
async fn document_versions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let records = &state.records;
    find(records, &org, "documents", &id).await?;
    let mut all = having(records, &org, "document-versions", "document", &id).await?;
    all.reverse();
    Ok(Json(items(&all)))
}

pub fn items(all: &[RecordView]) -> Value {
    json!({ "items": all.iter().map(RecordView::json).collect::<Vec<_>>() })
}

// ---- Contracts ----

pub async fn new_contract(
    records: &Records,
    org: &str,
    by: &str,
    input: &ContractInput,
) -> ApiResult<RecordView> {
    let types = records.choices(org, "contracts", "type");
    let mut values = rules::check_contract(input, true, &types).map_err(ApiError::invalid)?;
    values.insert("signingStatus".into(), json!("unsigned"));
    create_numbered(records, org, "contracts", values, by).await
}

async fn create_contract(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<ContractInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = viewer(&state, &headers, &org).await?;
    let contract = new_contract(&state.records, &org, &email, &input).await?;
    Ok(created(&contract))
}

pub async fn change_contract(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    input: &ContractInput,
) -> ApiResult<RecordView> {
    let current = find(records, org, "contracts", id).await?;
    editable(&current, CONTRACT_LOCKED)?;
    let types = records.choices(org, "contracts", "type");
    let set = rules::check_contract(input, false, &types).map_err(ApiError::invalid)?;
    let version = input.version;
    let saved = save(records, org, "contracts", &current, set, version, by).await?;
    signing::tell_readers(records, org, "contracts", &saved).await?;
    Ok(saved)
}

async fn edit_contract(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ContractInput>,
) -> ApiResult<Json<Value>> {
    let email = viewer(&state, &headers, &org).await?;
    let saved = change_contract(&state.records, &org, &email, &id, &input).await?;
    Ok(Json(saved.json()))
}

#[derive(Deserialize, Default)]
struct VersionInput {
    version: Option<i64>,
}

/// Archiving keeps the contract (and its signatures) but takes it out of force; nobody can sign it any more.
pub async fn close_contract(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    version: Option<i64>,
) -> ApiResult<RecordView> {
    let current = find(records, org, "contracts", id).await?;
    let set = Map::from_iter([("status".to_owned(), json!("archived"))]);
    let saved = save(records, org, "contracts", &current, set, version, by).await?;
    signing::withdraw(records, org, by, "contracts", id).await?;
    Ok(saved)
}

async fn archive_contract(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    body: Option<Json<VersionInput>>,
) -> ApiResult<Json<Value>> {
    let email = viewer(&state, &headers, &org).await?;
    let version = body.and_then(|b| b.0.version);
    let saved = close_contract(&state.records, &org, &email, &id, version).await?;
    Ok(Json(saved.json()))
}

// ---- Policies ----

async fn slug_taken(
    records: &Records,
    org: &str,
    slug: &str,
    except: Option<&str>,
) -> ApiResult<bool> {
    Ok(having(records, org, "policies", "slug", slug)
        .await?
        .iter()
        .any(|p| Some(p.id.as_str()) != except))
}

fn consent_errors(values: &Map<String, Value>) -> ApiResult<()> {
    if text(values, "category").as_deref() != Some("consent") {
        return Ok(());
    }
    let title = text(values, "title").unwrap_or_default();
    let e = rules::check_consent(&title, wording(values));
    if e.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(e))
    }
}

/// What the form cannot know: a class that does not fit who can see the policy, an owner who is not one of us.
async fn policy_errors(
    records: &Records,
    org: &str,
    before: &Map<String, Value>,
    after: &Map<String, Value>,
) -> ApiResult<()> {
    let mut e = rules::check_class(after);
    let owner = text(after, "ownerEmail").unwrap_or_default();
    let same = Some(&owner) == text(before, "ownerEmail").as_ref();
    if !owner.is_empty() && !same && !compliance::is_member(records, org, &owner).await? {
        e.insert("ownerEmail".into(), compliance::NOT_OURS.into());
    }
    if e.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(e))
    }
}

/// Publishing a wording approves it: who did and when.
fn approve(values: &mut Map<String, Value>, by: &str) {
    values.insert("approvedBy".into(), json!(by));
    values.insert("approvedAt".into(), json!(rules::now_rfc3339()));
}

pub async fn new_policy(
    records: &Records,
    org: &str,
    by: &str,
    input: &PolicyInput,
) -> ApiResult<RecordView> {
    let categories = records.choices(org, "policies", "category");
    let mut values = rules::check_policy(input, true, &categories).map_err(ApiError::invalid)?;
    consent_errors(&values)?;
    let slug = text(&values, "slug").unwrap_or_default();
    if slug_taken(records, org, &slug, None).await? {
        return Err(field_error("slug", SLUG_TAKEN));
    }
    policy_errors(records, org, &Map::new(), &values).await?;
    if text(&values, "status").as_deref() == Some("published") {
        approve(&mut values, by);
    }
    values.insert("editedBy".into(), json!(by));
    values.insert("versionCount".into(), json!(0));
    create_numbered(records, org, "policies", values, by).await
}

async fn create_policy(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<PolicyInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = viewer(&state, &headers, &org).await?;
    let policy = new_policy(&state.records, &org, &email, &input).await?;
    Ok(created(&policy))
}

/// Saving new wording keeps the old one as a version, written by whoever wrote it; when asked, everyone who
/// accepted the policy is told. A small correction asks nobody to accept it again. Only owners and admins may choose
/// either (`manages`).
pub async fn change_policy(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    input: &PolicyInput,
    manages: bool,
) -> ApiResult<Value> {
    let current = find(records, org, "policies", id).await?;
    let categories = records.choices(org, "policies", "category");
    let mut set = rules::check_policy(input, false, &categories).map_err(ApiError::invalid)?;
    let mut after = current.values.clone();
    after.extend(set.clone());
    consent_errors(&after)?;
    policy_errors(records, org, &current.values, &after).await?;
    if let Some(slug) = text(&set, "slug")
        && slug_taken(records, org, &slug, Some(id)).await?
    {
        return Err(field_error("slug", SLUG_TAKEN));
    }
    let new_words = wording(&current.values) != wording(&after);
    let reworded = new_words || text(&current.values, "title") != text(&after, "title");
    let wants_notice = input.notify == Some(true) && new_words;
    let published = |v: &Map<String, Value>| text(v, "status").as_deref() == Some("published");
    let small = input.small_fix == Some(true) && new_words && published(&current.values);
    if (wants_notice || small) && !manages {
        return Err(ApiError::forbidden(MANAGERS_ONLY));
    }
    if small {
        let still = rules::after_small_fix(&current.values);
        set.insert("stillAccepted".into(), json!(still));
    } else if new_words {
        set.insert("stillAccepted".into(), Value::Null);
    }
    // A small correction leaves the approval of the wording it corrects.
    if published(&after) && !small && (new_words || !published(&current.values)) {
        approve(&mut set, by);
    }
    let edits = json!(count(&current.values, "versionCount") + 1);
    if reworded {
        set.insert("editedBy".into(), json!(by));
        set.insert("versionCount".into(), edits.clone());
    }
    let version = input.version;
    let mut policy = save(records, org, "policies", &current, set, version, by).await?;
    if reworded {
        let mut version = rules::policy_snapshot(&current.values);
        version.insert("policy".into(), json!(id));
        version.insert("versionNo".into(), edits);
        if text(&version, "editedBy").is_none() {
            version.insert("editedBy".into(), json!(current.created_by));
        }
        let module = "policy-versions";
        records
            .create(org, module, &version, None, &Actor::person(by))
            .await?;
        trim_versions(records, org, module, "policy", id, by).await?;
    }
    let mut notified = 0;
    if wants_notice && published(&policy.values) {
        let summary = input.notify_summary.clone().unwrap_or_default();
        (policy, notified) = send_notices(records, org, &policy, &summary, by).await?;
    }
    Ok(json!({ "policy": policy.json(), "notified": notified }))
}

async fn edit_policy(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<PolicyInput>,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    let manages = !limited(&user, &access);
    let answer = change_policy(&state.records, &org, &user.email, &id, &input, manages).await?;
    Ok(Json(answer))
}

fn wording_of(r: &RecordView, current: bool) -> Wording {
    Wording {
        id: r.id.clone(),
        version_no: 0,
        title: text(&r.values, "title").unwrap_or_default(),
        slug: text(&r.values, "slug").unwrap_or_default(),
        content: wording(&r.values).to_owned(),
        content_hash: text(&r.values, "contentHash").unwrap_or_default(),
        edited_by: text(&r.values, "editedBy").unwrap_or_else(|| r.created_by.clone()),
        approved_by: text(&r.values, "approvedBy").unwrap_or_default(),
        created_at: if current {
            r.updated_at.clone()
        } else {
            r.created_at.clone()
        },
        is_current: current,
    }
}

pub async fn history(records: &Records, org: &str, policy: &RecordView) -> ApiResult<Vec<Wording>> {
    let stored = having(records, org, "policy-versions", "policy", &policy.id)
        .await?
        .iter()
        .map(|v| wording_of(v, false))
        .collect();
    Ok(rules::policy_history(stored, wording_of(policy, true)))
}

async fn policy_versions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let policy = find(&state.records, &org, "policies", &id).await?;
    let mut all = history(&state.records, &org, &policy).await?;
    all.reverse();
    Ok(Json(json!({ "items": all })))
}

/// Everyone who accepted any wording of the policy, once each.
async fn audience(records: &Records, org: &str, policy: &str) -> ApiResult<Vec<(String, String)>> {
    let rows: Vec<(String, String)> = having(records, org, "acceptances", "policy", policy)
        .await?
        .iter()
        .map(|a| {
            (
                text(&a.values, "email").unwrap_or_default(),
                text(&a.values, "name").unwrap_or_default(),
            )
        })
        .collect();
    Ok(rules::recipients(&rows))
}

/// How many people a change notice would reach.
async fn reach(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let policy = find(&state.records, &org, "policies", &id).await?;
    let people = audience(&state.records, &org, &id).await?;
    let hash = rules::content_hash(wording(&policy.values));
    Ok(Json(json!({
        "count": people.len(),
        "alreadyNotified": text(&policy.values, "lastNotifiedHash").as_deref() == Some(hash.as_str()),
        "lastNotifiedAt": policy.values.get("lastNotifiedAt"),
        "lastNotifiedCount": policy.values.get("lastNotifiedCount"),
    })))
}

/// Where a policy can be read: the address it is published at, else its public page when those are open.
async fn policy_link(
    records: &Records,
    org: &str,
    policy: &RecordView,
) -> ApiResult<Option<String>> {
    if let Some(url) = text(&policy.values, "url") {
        return Ok(Some(url));
    }
    let open = settings::read(records, org).await?.public_pages
        && rules::audience(&policy.values) == rules::EVERYONE;
    let slug = text(&policy.values, "slug").unwrap_or_default();
    Ok(open.then(|| format!("{}/policies/{slug}", settings::public_url(org))))
}

/// Queues one notice per person (the Communications portal sends them) and stamps the policy.
async fn send_notices(
    records: &Records,
    org: &str,
    policy: &RecordView,
    summary: &str,
    email: &str,
) -> ApiResult<(RecordView, usize)> {
    let people = audience(records, org, &policy.id).await?;
    let hash = rules::content_hash(wording(&policy.values));
    let title = text(&policy.values, "title").unwrap_or_default();
    let link = policy_link(records, org, policy).await?;
    let about = [
        ("policy", json!(policy.id)),
        ("policyUrl", json!(link)),
        ("contentHash", json!(hash)),
    ];
    for (to, name) in &people {
        Letter {
            kind: "policy",
            subject: format!("{title} has changed"),
            name: name.clone(),
            lines: vec![format!(
                "You accepted “{title}” before. Its wording has changed since."
            )],
            quote: summary.to_owned(),
            button: link.clone().map(|url| ("Read the new wording", url)),
            facts: vec![(
                "In force from",
                text(&policy.values, "effectiveDate").unwrap_or_default(),
            )],
            ..Letter::default()
        }
        .send(records, org, to, &about, email)
        .await?;
    }
    let set = Map::from_iter([
        ("lastNotifiedAt".to_owned(), json!(rules::now_rfc3339())),
        ("lastNotifiedCount".to_owned(), json!(people.len())),
        ("lastNotifiedHash".to_owned(), json!(hash)),
    ]);
    let saved = save(records, org, "policies", policy, set, None, email).await?;
    Ok((saved, people.len()))
}

#[derive(Deserialize, Default)]
struct NotifyInput {
    summary: Option<String>,
}

pub async fn tell_change(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    summary: &str,
) -> ApiResult<Value> {
    let policy = find(records, org, "policies", id).await?;
    if text(&policy.values, "status").as_deref() != Some("published") {
        return Err(refuse("Publish the policy before telling people about it"));
    }
    let hash = rules::content_hash(wording(&policy.values));
    if text(&policy.values, "lastNotifiedHash").as_deref() == Some(hash.as_str()) {
        return Err(clash(ALREADY_NOTIFIED));
    }
    if summary.chars().count() > rules::NOTE_MAX {
        return Err(field_error(
            "summary",
            "Please keep the summary under 1000 characters",
        ));
    }
    let (policy, notified) = send_notices(records, org, &policy, summary, by).await?;
    Ok(json!({ "policy": policy.json(), "notified": notified }))
}

async fn notify(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<NotifyInput>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    let summary = input.summary.unwrap_or_default();
    let answer = tell_change(&state.records, &org, &email, &id, &summary).await?;
    Ok(Json(answer))
}

// ---- Acceptances ----

/// Records that someone accepted the current wording of each policy: accepting the same wording again refreshes
/// the record instead of adding another. A new acceptance is confirmed to the person by email.
pub async fn record_acceptance(
    records: &Records,
    org: &str,
    by: &str,
    input: &AcceptanceInput,
) -> ApiResult<Vec<RecordView>> {
    let clean = rules::check_acceptance(input).map_err(ApiError::invalid)?;
    let mut policies = Vec::new();
    for id in &clean.policy_ids {
        let p = records
            .get(org, "policies", id)
            .await?
            .filter(|p| {
                p.deleted_at.is_none() && text(&p.values, "status").as_deref() == Some("published")
            })
            .ok_or_else(|| field_error("policyIds", POLICY_NOT_FOUND))?;
        policies.push(p);
    }
    let now = rules::now_rfc3339();
    let mut saved = Vec::new();
    let mut fresh: Vec<&RecordView> = Vec::new();
    for p in &policies {
        let hash = rules::content_hash(wording(&p.values));
        let values = acceptance_of(p, &hash, &clean, &now);
        saved.push(
            match accepted(records, org, &clean.email, &p.id, &hash).await? {
                Some(a) => save(records, org, "acceptances", &a, values, None, by).await?,
                None => {
                    fresh.push(p);
                    records
                        .create(org, "acceptances", &values, None, &Actor::person(by))
                        .await?
                }
            },
        );
    }
    receipt(records, org, by, &clean, &fresh, &now).await?;
    Ok(saved)
}

/// What is kept of a person accepting one wording of a policy.
pub fn acceptance_of(
    p: &RecordView,
    hash: &str,
    who: &CleanAcceptance,
    at: &str,
) -> Map<String, Value> {
    let copied = |key: &str| p.values.get(key).cloned().unwrap_or(Value::Null);
    Map::from_iter([
        ("email".to_owned(), json!(who.email)),
        ("name".to_owned(), json!(who.name)),
        ("policy".to_owned(), json!(p.id)),
        ("policyNo".to_owned(), copied("policyNo")),
        ("policyTitle".to_owned(), copied("title")),
        ("policySlug".to_owned(), copied("slug")),
        ("contentHash".to_owned(), json!(hash)),
        ("policyUpdatedAt".to_owned(), json!(p.updated_at)),
        ("method".to_owned(), json!(who.method)),
        ("surface".to_owned(), json!(who.surface)),
        ("signedName".to_owned(), json!(who.signed_name)),
        ("organization".to_owned(), json!(who.organization)),
        ("acceptedAt".to_owned(), json!(at)),
        // Whoever accepts has an account, whatever was asked before.
        ("accountDeletedAt".to_owned(), Value::Null),
    ])
}

/// Emails a person what they just accepted for the first time, where the organization wants that.
pub async fn receipt(
    records: &Records,
    org: &str,
    by: &str,
    who: &CleanAcceptance,
    fresh: &[&RecordView],
    at: &str,
) -> ApiResult<()> {
    if fresh.is_empty() || !settings::read(records, org).await?.receipts {
        return Ok(());
    }
    let mut facts = Vec::new();
    for p in fresh {
        let title = text(&p.values, "title").unwrap_or_default();
        let link = policy_link(records, org, p).await?.unwrap_or_default();
        facts.push(("Accepted", format!("{title} {link}")));
    }
    facts.push(("On", at.to_owned()));
    Letter {
        kind: "receipt",
        subject: "What you accepted".into(),
        name: who.name.clone(),
        lines: vec!["Thank you. This is for your records; there is nothing to do.".into()],
        facts,
        ..Letter::default()
    }
    .send(records, org, &who.email, &[], by)
    .await
}

/// The person's acceptance of exactly this wording of a policy.
pub async fn accepted(
    records: &Records,
    org: &str,
    email: &str,
    policy: &str,
    hash: &str,
) -> ApiResult<Option<RecordView>> {
    let matching = Map::from_iter([
        ("email".to_owned(), json!(email)),
        ("policy".to_owned(), json!(policy)),
        ("contentHash".to_owned(), json!(hash)),
    ]);
    let all = records.all(org, "acceptances", &matching).await?;
    Ok(all.into_iter().next())
}

async fn accept(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<AcceptanceInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = viewer(&state, &headers, &org).await?;
    let saved = record_acceptance(&state.records, &org, &email, &input).await?;
    Ok((StatusCode::CREATED, Json(items(&saved))))
}

/// The published policies that must be accepted and are not, in their current wording (or one that only small
/// corrections replaced), among the acceptances `mine` of
/// one person.
pub async fn outstanding(
    records: &Records,
    org: &str,
    mine: &[RecordView],
) -> ApiResult<Vec<RecordView>> {
    let accepted: Vec<String> = mine
        .iter()
        .map(|a| {
            rules::acceptance_key(
                &text(&a.values, "policy").unwrap_or_default(),
                &text(&a.values, "contentHash").unwrap_or_default(),
            )
        })
        .collect();
    let mut left = having(records, org, "policies", "status", "published").await?;
    left.retain(|p| {
        let good = rules::good_hashes(&p.values);
        let has = |hash: &String| accepted.contains(&rules::acceptance_key(&p.id, hash));
        p.values.get("requiresAcceptance").and_then(Value::as_bool) != Some(false)
            && !good.iter().any(has)
    });
    Ok(left)
}

/// Writes on everything a person accepted that their account is gone; what they accepted stays on record.
pub async fn account_deleted(records: &Records, org: &str, email: &str, by: &str) -> ApiResult<()> {
    let now = rules::now_rfc3339();
    for a in having(records, org, "acceptances", "email", email).await? {
        if text(&a.values, "accountDeletedAt").is_none() {
            let set = Map::from_iter([("accountDeletedAt".to_owned(), json!(now))]);
            save(records, org, "acceptances", &a, set, None, by).await?;
        }
    }
    Ok(())
}

/// One acceptance in full: the wording that was accepted, every wording since, who else accepted the same one, the
/// person's other acceptances and the published policies they have not accepted in their current wording.
async fn acceptance_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let records = &state.records;
    let acceptance = find(records, &org, "acceptances", &id).await?;
    let email = text(&acceptance.values, "email").unwrap_or_default();
    let hash = text(&acceptance.values, "contentHash").unwrap_or_default();
    let policy = match text(&acceptance.values, "policy") {
        Some(p) => records
            .get(&org, "policies", &p)
            .await?
            .filter(|p| p.deleted_at.is_none()),
        None => None,
    };
    let versions = match &policy {
        Some(p) => history(records, &org, p).await?,
        None => Vec::new(),
    };
    let accepted_version = versions
        .iter()
        .rev()
        .find(|w| w.content_hash == hash)
        .cloned();
    let mut mine = having(records, &org, "acceptances", "email", &email).await?;
    mine.sort_by_key(|a| std::cmp::Reverse(text(&a.values, "acceptedAt")));
    let mut left = outstanding(records, &org, &mine).await?;
    let works_here = records.staff().is_staff(&org, &email).await?;
    left.retain(|p| match rules::audience(&p.values) {
        rules::EVERYONE => true,
        rules::STAFF => works_here,
        _ => false,
    });
    let mut others = having(records, &org, "acceptances", "contentHash", &hash).await?;
    others.retain(|a| {
        a.id != acceptance.id && a.values.get("policy") == acceptance.values.get("policy")
    });
    others.sort_by_key(|a| std::cmp::Reverse(text(&a.values, "acceptedAt")));
    let same_wording = others.len();
    others.truncate(rules::PERSON_ACCEPTANCES);
    mine.truncate(rules::PERSON_ACCEPTANCES);
    Ok(Json(json!({
        "acceptance": acceptance.json(),
        "policy": policy.as_ref().map(RecordView::json),
        "acceptedVersion": accepted_version,
        "stillCounts": policy.as_ref().is_some_and(|p| rules::good_hashes(&p.values).contains(&hash)),
        "isCurrent": accepted_version.as_ref().is_some_and(|w| w.is_current),
        "policyHistory": versions,
        "personAcceptances": mine.iter().map(RecordView::json).collect::<Vec<_>>(),
        "outstanding": left.iter().map(RecordView::json).collect::<Vec<_>>(),
        "sameWordingCount": same_wording,
        "sameWording": others.iter().map(RecordView::json).collect::<Vec<_>>(),
    })))
}

// ---- Grievance officer ----

pub const OFFICER: &str = "grievance-officer";

async fn officer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer(&state, &headers, &org).await?;
    let found = find_one(&state.records, &org, OFFICER).await?;
    Ok(Json(
        json!({ "officer": found.as_ref().map(RecordView::json) }),
    ))
}

#[derive(Deserialize)]
struct OfficerBody {
    #[serde(flatten)]
    input: OfficerInput,
    version: Option<i64>,
}

/// The one grievance officer the organization publishes: saved over the last one.
async fn save_officer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<OfficerBody>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    let records = &state.records;
    let values = rules::check_officer(&body.input).map_err(ApiError::invalid)?;
    let saved = match find_one(records, &org, OFFICER).await? {
        Some(o) => save(records, &org, OFFICER, &o, values, body.version, &email).await?,
        None => {
            records
                .create(&org, OFFICER, &values, None, &Actor::person(&email))
                .await?
        }
    };
    Ok(Json(json!({ "officer": saved.json() })))
}

// ---- Grievances ----

/// The officer's name and how to reach them, for the emails people get.
async fn officer_facts(records: &Records, org: &str) -> ApiResult<Vec<(&'static str, String)>> {
    let found = find_one(records, org, OFFICER).await?;
    let get = |key: &str| {
        found
            .as_ref()
            .and_then(|o| text(&o.values, key))
            .unwrap_or_default()
    };
    Ok(vec![
        ("Grievance officer", get("name")),
        ("Email", get("email")),
        ("Phone", get("phone")),
        ("Address", get("address")),
    ])
}

/// Where the team opens a page of this portal.
pub fn page_url(org: &str, section: &str) -> String {
    format!(
        "{}/o/{org}/{section}",
        portal_engine::config::portal_url("legal")
    )
}

/// A person's letter about their grievance, appeal or request, then the alert to the team when it is new.
pub struct Arrived<'a> {
    pub kind: &'static str,
    pub what: &'static str,
    pub section: &'static str,
    pub number: String,
    pub subject: &'a str,
    pub name: &'a str,
    /// Blank when they gave none: then only the team is told.
    pub email: &'a str,
    pub story: &'a str,
    pub facts: Vec<(&'static str, String)>,
    /// Whether the team is alerted.
    pub alert: bool,
}

impl Arrived<'_> {
    pub async fn tell(self, records: &Records, org: &str, by: &str) -> ApiResult<()> {
        let mut facts = vec![("Reference", self.number.clone())];
        facts.extend(self.facts);
        if !self.email.is_empty() {
            Letter {
                kind: self.kind,
                subject: format!("We received your {} {}", self.what, self.number),
                name: self.name.to_owned(),
                lines: vec![format!(
                    "Your {} “{}” has reached us. We will write to this address when there is news.",
                    self.what, self.subject
                )],
                facts,
                ..Letter::default()
            }
            .send(records, org, self.email, &[], by)
            .await?;
        }
        if !self.alert {
            return Ok(());
        }
        let from = [self.name, self.email].map(str::trim).join(" ");
        let who = if from.trim().is_empty() {
            "Somebody"
        } else {
            from.trim()
        };
        let chosen = settings::read(records, org).await?;
        Letter {
            kind: "alert",
            subject: format!("New {} {}: {}", self.what, self.number, self.subject),
            lines: vec![format!("{who} wrote:")],
            quote: self.story.to_owned(),
            button: Some(("Open it", page_url(org, self.section))),
            ..Letter::default()
        }
        .alert(records, org, &chosen, by)
        .await
    }
}

/// Tells whoever raised a grievance or request, and the team, that it arrived.
pub async fn tell_arrived(
    records: &Records,
    org: &str,
    by: &str,
    module: &'static str,
    r: &RecordView,
) -> ApiResult<()> {
    let get = |key: &str| text(&r.values, key).unwrap_or_default();
    let (subject, name) = (get("subject"), get("name"));
    let (email, story) = (get("email"), get("description"));
    let (kind, what, section, number, facts) = if module == "grievances" {
        let facts = officer_facts(records, org).await?;
        (
            "grievance",
            "grievance",
            "grievances",
            get("grievanceNo"),
            facts,
        )
    } else {
        let facts = vec![("Needed by", get("neededBy"))];
        ("request", "request", "requests", get("requestNo"), facts)
    };
    Arrived {
        kind,
        what,
        section,
        number,
        subject: &subject,
        name: &name,
        email: &email,
        story: &story,
        facts,
        alert: true,
    }
    .tell(records, org, by)
    .await
}

pub async fn new_grievance(
    records: &Records,
    org: &str,
    by: &str,
    input: &GrievanceInput,
) -> ApiResult<RecordView> {
    let values = rules::check_grievance(input).map_err(ApiError::invalid)?;
    open_grievance(records, org, by, values).await
}

/// Numbers a checked grievance and tells the person and the team.
pub async fn open_grievance(
    records: &Records,
    org: &str,
    by: &str,
    values: Map<String, Value>,
) -> ApiResult<RecordView> {
    let g = create_numbered(records, org, "grievances", values, by).await?;
    tell_arrived(records, org, by, "grievances", &g).await?;
    Ok(g)
}

async fn create_grievance(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<GrievanceInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = viewer(&state, &headers, &org).await?;
    let g = new_grievance(&state.records, &org, &email, &input).await?;
    Ok(created(&g))
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct StatusInput {
    /// received, in-review, resolved or rejected.
    status: String,
    /// Internal note: what was done. It is not emailed.
    resolution: Option<String>,
    version: Option<i64>,
}

/// The officer moves a grievance along; closing it stamps when and by whom, and the person is emailed.
pub async fn move_grievance(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    input: &StatusInput,
) -> ApiResult<RecordView> {
    if !rules::GRIEVANCE_STATUSES.contains(&input.status.as_str()) {
        return Err(field_error("status", "Unknown grievance status"));
    }
    let current = find(records, org, "grievances", id).await?;
    let now = rules::now_rfc3339();
    let before = text(&current.values, "resolvedAt");
    let resolved_at = rules::closed_at(&input.status, before.as_deref(), &now);
    let mut set = Map::from_iter([
        ("status".to_owned(), json!(input.status)),
        ("resolvedAt".to_owned(), json!(resolved_at)),
        ("handledBy".to_owned(), json!(by)),
    ]);
    if let Some(r) = &input.resolution {
        set.insert("resolution".into(), json!(rules::clip_resolution(r.trim())));
    }
    let version = input.version;
    let saved = save(records, org, "grievances", &current, set, version, by).await?;
    if text(&current.values, "status") != text(&saved.values, "status") {
        let get = |key: &str| text(&saved.values, key).unwrap_or_default();
        let number = get("grievanceNo");
        let news = match input.status.as_str() {
            "received" => "has been opened again",
            "in-review" => "is being looked into",
            "resolved" => "has been resolved",
            _ => "has been closed without action",
        };
        let mut facts = vec![("Reference", number.clone())];
        facts.extend(officer_facts(records, org).await?);
        Letter {
            kind: "grievance",
            subject: format!("Your grievance {number} {news}"),
            name: get("name"),
            lines: vec![
                format!("Your grievance “{}” {news}.", get("subject")),
                "You can answer the grievance officer below if you want to add something.".into(),
            ],
            facts,
            ..Letter::default()
        }
        .send(records, org, &get("email"), &[], by)
        .await?;
    }
    Ok(saved)
}

async fn grievance_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<StatusInput>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    let saved = move_grievance(&state.records, &org, &email, &id, &input).await?;
    Ok(Json(saved.json()))
}

// ---- Appeals ----

/// Logs an appeal and tells both sides. A person has one waiting appeal about the same thing at most.
pub async fn new_appeal(
    records: &Records,
    org: &str,
    by: &str,
    input: &AppealInput,
) -> ApiResult<RecordView> {
    let values = rules::check_appeal(input).map_err(ApiError::invalid)?;
    let get = |key: &str| text(&values, key).unwrap_or_default();
    let (subject, email) = (get("subject"), get("appellantEmail"));
    let waiting = having(records, org, "appeals", "appellantEmail", &email).await?;
    let same = |a: &RecordView| {
        text(&a.values, "status").as_deref() == Some("pending")
            && text(&a.values, "subject").is_some_and(|s| s.eq_ignore_ascii_case(&subject))
    };
    if waiting.iter().any(same) {
        return Err(clash(ALREADY_APPEALED));
    }
    let (name, story) = (get("appellantName"), get("message"));
    let a = create_numbered(records, org, "appeals", values, by).await?;
    Arrived {
        kind: "appeal",
        what: "appeal",
        section: "appeals",
        number: text(&a.values, "appealNo").unwrap_or_default(),
        subject: &subject,
        name: &name,
        email: &email,
        story: &story,
        facts: Vec::new(),
        alert: true,
    }
    .tell(records, org, by)
    .await?;
    Ok(a)
}

async fn create_appeal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<AppealInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let email = viewer(&state, &headers, &org).await?;
    let a = new_appeal(&state.records, &org, &email, &input).await?;
    Ok(created(&a))
}

#[derive(Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct DecisionInput {
    /// accept or deny.
    decision: String,
    /// What the person will read; needed to deny.
    note: Option<String>,
}

/// Accepts or denies a pending appeal, once, and emails the decision.
pub async fn settle_appeal(
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    input: &DecisionInput,
) -> ApiResult<RecordView> {
    let current = find(records, org, "appeals", id).await?;
    if text(&current.values, "status").as_deref() != Some("pending") {
        return Err(clash(ALREADY_DECIDED));
    }
    let (status, note) =
        rules::check_decision(&input.decision, input.note.as_deref()).map_err(|m| {
            let key = if m.starts_with("Choose") {
                "decision"
            } else {
                "note"
            };
            field_error(key, &m)
        })?;
    let set = Map::from_iter([
        ("status".to_owned(), json!(status)),
        ("decisionNote".to_owned(), json!(note)),
        ("decidedBy".to_owned(), json!(by)),
        ("decidedAt".to_owned(), json!(rules::now_rfc3339())),
    ]);
    // Two officers deciding at once: the second sees the first's decision, not a silent overwrite.
    let saved = match save(records, org, "appeals", &current, set, None, by).await {
        Err(e) if e.status == StatusCode::CONFLICT => return Err(clash(ALREADY_DECIDED)),
        other => other?,
    };
    let get = |key: &str| text(&saved.values, key).unwrap_or_default();
    let number = get("appealNo");
    Letter {
        kind: "appeal",
        subject: format!("Your appeal {number} was {status}"),
        name: get("appellantName"),
        lines: vec![if status == "accepted" {
            format!(
                "Your appeal about “{}” was accepted: the decision is lifted.",
                get("subject")
            )
        } else {
            format!(
                "Your appeal about “{}” was denied: the decision stays.",
                get("subject")
            )
        }],
        quote: note,
        facts: vec![("Reference", number)],
        ..Letter::default()
    }
    .send(records, org, &get("appellantEmail"), &[], by)
    .await?;
    Ok(saved)
}

async fn decide(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<DecisionInput>,
) -> ApiResult<Json<Value>> {
    let email = manager(&state, &headers, &org).await?;
    let saved = settle_appeal(&state.records, &org, &email, &id, &input).await?;
    Ok(Json(saved.json()))
}
