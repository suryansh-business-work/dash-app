//! The tech API, under `/api/o/{org}/tech/...` (behind the engine's write guard), plus the table API that a personal
//! token opens (`/api/tech/table/{org}/{module}`). Records stay in the portal's modules; these routes add the checks,
//! calculations and workflows the plain module API cannot do.

use crate::clock::{flag, format, now_ms, parse, text, today};
use crate::dns::{self, CERTIFICATE, DOMAIN, Pair, PairState, Rec};
use crate::domains;
use crate::envkeys;
use crate::flags::{self, Flag, FlagInput, Subject};
use crate::limits::{self, Live, RULES};
use crate::packages;
use crate::ratelimit::{self, Request, Rule, RuleInput};
use crate::runtime::{self, Event};
use crate::schedule;
use crate::settings;
use crate::store;
use crate::upkeep::{self, PACKAGES};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use portal_engine::auth::User;
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited, list_query};
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::tenancy::OrgAccess;
use portal_engine::values::FieldErrors;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

pub fn router(live: Live) -> Router<AppState> {
    let t = "/o/{org}/tech";
    Router::new()
        .route(&format!("{t}/flags"), get(list_flags).post(create_flag))
        .route(&format!("{t}/flags/export"), get(export_flags))
        .route(&format!("{t}/flags/import"), post(import_flags))
        .route(&format!("{t}/flags/evaluate"), post(evaluate_flags))
        .route(
            &format!("{t}/flags/{{id}}"),
            put(update_flag).delete(delete_flag),
        )
        .route(&format!("{t}/flags/{{id}}/toggle"), post(toggle_flag))
        .route(&format!("{t}/expiry"), get(expiry))
        .route(&format!("{t}/dns/staging"), get(staging))
        .route(&format!("{t}/dns/staging/sync"), post(sync_staging))
        .route(&format!("{t}/dns/staging/sync-all"), post(sync_all))
        .route(&format!("{t}/dns/routes"), get(port_map))
        .route(&format!("{t}/rate-limits/rules"), post(create_rule))
        .route(&format!("{t}/rate-limits/rules/{{id}}"), put(update_rule))
        .route(&format!("{t}/rate-limits/test"), post(test_request))
        .route(&format!("{t}/rate-limits/simulate"), post(simulate))
        .route(&format!("{t}/settings"), get(get_settings))
        .route(&format!("{t}/settings/{{section}}"), put(put_settings))
        .route(&format!("{t}/backups/summary"), get(backup_summary))
        .route(&format!("{t}/backups/prune"), post(prune_backups))
        .route(&format!("{t}/runtime"), get(runtime_health))
        .route(&format!("{t}/runtime/failures"), get(route_failures))
        .route(&format!("{t}/runtime/own"), get(own_errors))
        .route(
            &format!("{t}/runtime/jobs"),
            get(scheduled_jobs).post(run_job),
        )
        .route(&format!("{t}/packages"), get(package_report))
        .route(&format!("{t}/packages/check"), post(check_package))
        .route(&format!("{t}/environments"), get(environments))
        .route(
            &format!("{t}/table-token"),
            get(token_info).post(rotate_token).delete(revoke_token),
        )
        .route("/tech/table/{org}/{module}", get(table_api))
        .layer(Extension(live))
}

// ---- Shared helpers ----

fn view(r: &RecordView) -> Value {
    serde_json::to_value(r).unwrap_or(Value::Null)
}

fn views(rs: &[RecordView]) -> Vec<Value> {
    rs.iter().map(view).collect()
}

pub fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

pub fn clash(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, message)
}

pub fn field_error(key: &str, message: impl Into<String>) -> ApiError {
    let mut e = FieldErrors::new();
    e.insert(key.into(), message.into());
    ApiError::invalid(e)
}

/// Owners, admins and platform admins manage settings and decide requests; members work the records.
pub fn can_manage(user: &User, access: &OrgAccess) -> bool {
    user.admin || matches!(access.role.as_str(), "owner" | "admin")
}

pub async fn member(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
) -> ApiResult<(User, OrgAccess)> {
    state.org(headers, org).await
}

pub async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<User> {
    let (user, access) = state.org(headers, org).await?;
    if !can_manage(&user, &access) {
        return Err(ApiError::forbidden(
            "Only the organization's owners and admins can do this.",
        ));
    }
    Ok(user)
}

/// What dashapp runs for everyone (servers, backups, rate limits, certificates, builds): the platform team's alone.
pub async fn platform(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<User> {
    let (user, _) = state.org(headers, org).await?;
    if user.admin {
        Ok(user)
    } else {
        Err(ApiError::forbidden("This is for dashapp's platform team."))
    }
}

pub async fn every(records: &Records, org: &str, module: &str) -> ApiResult<Vec<RecordView>> {
    records.all(org, module, &Map::new()).await
}

pub async fn live_record(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    missing: &str,
) -> ApiResult<RecordView> {
    records
        .get(org, module, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found(missing))
}

fn changed_under_you() -> ApiError {
    clash("This record was changed a moment ago. Reload it and try again.")
}

/// Writes `values` over `current` (all of them: the module API's full-record update).
pub async fn write(
    records: &Records,
    org: &str,
    module: &str,
    current: &RecordView,
    values: &Map<String, Value>,
    version: i64,
    email: &str,
) -> ApiResult<RecordView> {
    match records
        .update(
            org,
            module,
            &current.id,
            values,
            version,
            &Actor::person(email),
        )
        .await?
    {
        Outcome::Done(v) => Ok(v),
        Outcome::Conflict(_) => Err(changed_under_you()),
        Outcome::NotFound => Err(ApiError::not_found("That record no longer exists.")),
    }
}

/// Sets some values of `current`, at its own version.
pub async fn set(
    records: &Records,
    org: &str,
    module: &str,
    current: &RecordView,
    changes: Map<String, Value>,
    email: &str,
) -> ApiResult<RecordView> {
    let mut values = current.values.clone();
    values.extend(changes);
    write(
        records,
        org,
        module,
        current,
        &values,
        current.version,
        email,
    )
    .await
}

fn created(key: &str, r: &RecordView) -> Response {
    (StatusCode::CREATED, Json(json!({ key: view(r) }))).into_response()
}

async fn all_settings(state: &AppState, org: &str) -> ApiResult<Map<String, Value>> {
    store::shown(&state.records.db, org).await
}

#[derive(Deserialize)]
pub struct Versioned<T> {
    pub version: i64,
    #[serde(flatten)]
    pub input: T,
}

// ---- Feature flags ----

const FLAGS: &str = "feature-flags";

async fn flag_set(records: &Records, org: &str) -> ApiResult<(Vec<RecordView>, Vec<Flag>)> {
    let rs = every(records, org, FLAGS).await?;
    let fs = rs.iter().map(Flag::from_record).collect();
    Ok((rs, fs))
}

async fn list_flags(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let (rs, fs) = flag_set(&state.records, &org).await?;
    let effective = flags::effective_states(&fs);
    let key_of: HashMap<&str, &str> = fs.iter().map(|f| (f.id.as_str(), f.key.as_str())).collect();
    let items: Vec<Value> = rs
        .iter()
        .zip(&fs)
        .map(|(r, f)| {
            let mut v = view(r);
            v["effective"] = json!(effective.get(&f.id) == Some(&true));
            v["groupKey"] = json!(f.group.as_deref().and_then(|g| key_of.get(g)).copied());
            v["children"] = json!(
                fs.iter()
                    .filter(|c| c.group.as_deref() == Some(f.id.as_str()))
                    .count()
            );
            v
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

/// Only owners and admins touch a protected flag, or say which flags are protected.
fn may_change(
    user: &User,
    access: &OrgAccess,
    current: Option<&RecordView>,
    protect: Option<bool>,
) -> ApiResult<()> {
    let is = current.is_some_and(|c| flag(&c.values, "protected"));
    if !can_manage(user, access) && (is || protect.is_some_and(|p| p != is)) {
        return Err(ApiError::forbidden(
            "This flag is protected: only the organization's owners and admins change it.",
        ));
    }
    Ok(())
}

/// The input checked, with its group checked against every flag.
fn checked_flag(
    input: &FlagInput,
    current: Option<&RecordView>,
    fs: &[Flag],
) -> ApiResult<Map<String, Value>> {
    let mut errors = FieldErrors::new();
    let mut v = match flags::check_input(input, current.map(|c| &c.values)) {
        Ok(v) => v,
        Err(e) => {
            errors = e;
            Map::new()
        }
    };
    let group = match &input.group {
        Some(g) => Some(g.as_str()),
        None => current
            .and_then(|c| c.values.get("group"))
            .and_then(Value::as_str),
    };
    match flags::check_group(fs, current.map(|c| c.id.as_str()), group) {
        Ok(g) => {
            v.insert("group".into(), json!(g));
        }
        Err(e) => {
            errors.insert("group".into(), e);
        }
    }
    if errors.is_empty() {
        Ok(v)
    } else {
        Err(ApiError::invalid(errors))
    }
}

async fn create_flag(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<FlagInput>,
) -> ApiResult<Response> {
    let (user, access) = member(&state, &headers, &org).await?;
    may_change(&user, &access, None, input.protected)?;
    let (_, fs) = flag_set(&state.records, &org).await?;
    let values = checked_flag(&input, None, &fs)?;
    let made = state
        .records
        .create(&org, FLAGS, &values, None, &Actor::person(&user.email))
        .await?;
    Ok(created("flag", &made))
}

async fn update_flag(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Versioned<FlagInput>>,
) -> ApiResult<Json<Value>> {
    let (user, access) = member(&state, &headers, &org).await?;
    let current = live_record(&state.records, &org, FLAGS, &id, "Feature flag not found").await?;
    may_change(&user, &access, Some(&current), body.input.protected)?;
    let (_, fs) = flag_set(&state.records, &org).await?;
    let values = checked_flag(&body.input, Some(&current), &fs)?;
    let saved = write(
        &state.records,
        &org,
        FLAGS,
        &current,
        &values,
        body.version,
        &user.email,
    )
    .await?;
    Ok(Json(json!({ "flag": view(&saved) })))
}

#[derive(Deserialize)]
struct Toggle {
    enabled: bool,
    version: i64,
}

async fn toggle_flag(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Toggle>,
) -> ApiResult<Json<Value>> {
    let (user, access) = member(&state, &headers, &org).await?;
    let current = live_record(&state.records, &org, FLAGS, &id, "Feature flag not found").await?;
    may_change(&user, &access, Some(&current), None)?;
    let mut values = current.values.clone();
    values.insert("enabled".into(), json!(body.enabled));
    let saved = write(
        &state.records,
        &org,
        FLAGS,
        &current,
        &values,
        body.version,
        &user.email,
    )
    .await?;
    Ok(Json(json!({ "flag": view(&saved) })))
}

async fn delete_flag(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let (user, _) = member(&state, &headers, &org).await?;
    let (rs, fs) = flag_set(&state.records, &org).await?;
    if rs
        .iter()
        .any(|r| r.id == id && flag(&r.values, "protected"))
    {
        return Err(clash(
            "This flag is protected. An owner or admin has to take the protection off first.",
        ));
    }
    flags::check_delete(&fs, &id).map_err(clash)?;
    match state
        .records
        .set_deleted(&org, FLAGS, &id, true, None, &Actor::person(&user.email))
        .await?
    {
        Outcome::Done(_) => Ok(StatusCode::NO_CONTENT),
        Outcome::Conflict(_) => Err(changed_under_you()),
        Outcome::NotFound => Err(ApiError::not_found("Feature flag not found")),
    }
}

async fn export_flags(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let (rs, fs) = flag_set(&state.records, &org).await?;
    Ok(Json(flags::export(&fs, &rs, &format(now_ms()))))
}

#[derive(Deserialize)]
struct ImportQuery {
    #[serde(default)]
    preview: bool,
}

/// An export file: new keys are created, known keys updated (their own rollout, targeting and owner stay), then
/// groups are set by key. A file with any unreadable flag is refused whole. `?preview=true` only says what would
/// happen to each flag.
async fn import_flags(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<ImportQuery>,
    Json(file): Json<Value>,
) -> ApiResult<Json<Value>> {
    let (user, access) = member(&state, &headers, &org).await?;
    let entries = flags::parse_import(&file).map_err(refuse)?;
    for e in &entries {
        flags::check_key(&e.key).map_err(|m| refuse(format!("\"{}\": {m}", e.key)))?;
        flags::check_name(&e.name).map_err(|m| refuse(format!("\"{}\": {m}", e.key)))?;
    }
    let records = &state.records;
    let actor = Actor::person(&user.email);
    let (rs, fs) = flag_set(records, &org).await?;
    let own = |e: &flags::ImportEntry| {
        let key = e.key.trim().to_lowercase();
        rs.iter()
            .find(|r| text(&r.values, "key").as_deref() == Some(key.as_str()))
    };
    if q.preview {
        let group_of = |r: &RecordView| {
            let id = text(&r.values, "group")?;
            fs.iter().find(|f| f.id == id).map(|f| f.key.as_str())
        };
        let plan: Vec<Value> = entries
            .iter()
            .map(|e| {
                let mine = own(e);
                flags::planned(e, mine.map(|r| &r.values), mine.and_then(group_of))
            })
            .collect();
        return Ok(Json(json!({ "plan": plan })));
    }
    for e in &entries {
        may_change(&user, &access, own(e), None)?;
    }
    let (mut made, mut updated) = (0, 0);
    for e in &entries {
        let existing = own(e);
        let mut values =
            flags::imported(e, &existing.map(|r| r.values.clone()).unwrap_or_default());
        match existing {
            Some(r) => {
                write(records, &org, FLAGS, r, &values, r.version, &user.email).await?;
                updated += 1;
            }
            None => {
                values.insert("group".into(), Value::Null);
                records.create(&org, FLAGS, &values, None, &actor).await?;
                made += 1;
            }
        }
    }
    // Groups, now every key exists.
    let mut skipped: Vec<String> = Vec::new();
    for e in entries.iter().filter(|e| e.parent_key.is_some()) {
        let (rs, fs) = flag_set(records, &org).await?;
        let key = e.key.trim().to_lowercase();
        let Some(me) = rs
            .iter()
            .find(|r| text(&r.values, "key").as_deref() == Some(key.as_str()))
        else {
            continue;
        };
        let parent = e.parent_key.clone().flatten();
        let parent_id = match &parent {
            Some(pk) => match fs.iter().find(|f| &f.key == pk) {
                Some(p) => Some(p.id.clone()),
                None => {
                    skipped.push(format!("{key}: there is no group \"{pk}\"."));
                    continue;
                }
            },
            None => None,
        };
        if text(&me.values, "group") == parent_id {
            continue;
        }
        match flags::check_group(&fs, Some(&me.id), parent_id.as_deref()) {
            Ok(g) => {
                let mut values = me.values.clone();
                values.insert("group".into(), json!(g));
                write(records, &org, FLAGS, me, &values, me.version, &user.email).await?;
            }
            Err(m) => skipped.push(format!("{key}: {m}")),
        }
    }
    Ok(Json(
        json!({ "created": made, "updated": updated, "skipped": skipped }),
    ))
}

async fn evaluate_flags(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(subject): Json<Subject>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    if let Some(email) = subject
        .email
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty())
        && !portal_engine::values::is_email(email)
    {
        return Err(field_error(
            "email",
            "Enter an email address like name@example.com.",
        ));
    }
    let (_, fs) = flag_set(&state.records, &org).await?;
    Ok(Json(
        json!({ "decisions": flags::decide_all(&fs, &subject) }),
    ))
}

// ---- Domains, DNS and certificates ----

async fn expiry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    Ok(Json(expiry_of(&state.records, &org, user.admin).await?))
}

/// When domains and certificates run out, soonest first. A domain also says what the internet answered last, and the
/// registry's date counts before the typed one. The server's own certificates are the platform team's (`platform`).
pub async fn expiry_of(records: &Records, org: &str, platform: bool) -> ApiResult<Value> {
    let today = today();
    let live = domains::answers(records, org).await?;
    let row = |r: &RecordView, title: &str, t: dns::Thresholds| {
        let said = live.get(&r.id);
        let ends = domains::ends_on(text(&r.values, "expiresOn"), said);
        let days = ends
            .as_deref()
            .and_then(|d| crate::clock::days_between(&today, d));
        let level = dns::expiry_level(days, t);
        let auto = flag(&r.values, "autoRenew");
        json!({
            "id": r.id,
            "name": text(&r.values, title),
            "expiresOn": ends,
            "typed": text(&r.values, "expiresOn"),
            "live": said,
            "daysLeft": days,
            "level": level,
            "autoRenew": auto,
            "renewWarning": dns::renew_warning(auto, level),
        })
    };
    let by_days = |a: &Value, b: &Value| {
        let k = |v: &Value| v["daysLeft"].as_i64().unwrap_or(i64::MAX);
        k(a).cmp(&k(b))
    };
    let mut domains: Vec<Value> = every(records, org, "domains")
        .await?
        .iter()
        .map(|r| row(r, "domain", DOMAIN))
        .collect();
    let held = if platform {
        every(records, org, "ssl-certificates").await?
    } else {
        Vec::new()
    };
    let mut certificates: Vec<Value> = held
        .iter()
        .map(|r| row(r, "hostname", CERTIFICATE))
        .collect();
    domains.sort_by(by_days);
    certificates.sort_by(by_days);
    Ok(json!({ "today": today, "domains": domains, "certificates": certificates }))
}

#[derive(Deserialize)]
struct DomainQuery {
    domain: Option<String>,
}

async fn domain_records(
    records: &Records,
    org: &str,
    domain_id: &str,
) -> ApiResult<Vec<RecordView>> {
    let mut m = Map::new();
    m.insert("domain".into(), json!(domain_id));
    records.all(org, "dns-records", &m).await
}

async fn staging(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<DomainQuery>,
) -> ApiResult<Json<Value>> {
    platform(&state, &headers, &org).await?;
    let domains = every(&state.records, &org, "domains").await?;
    let list: Vec<Value> = domains
        .iter()
        .map(|d| json!({ "id": d.id, "domain": text(&d.values, "domain") }))
        .collect();
    let Some(id) = q.domain.filter(|d| !d.is_empty()) else {
        return Ok(Json(json!({ "domains": list, "compare": null })));
    };
    let d = domains
        .iter()
        .find(|d| d.id == id)
        .ok_or_else(|| ApiError::not_found("Domain not found"))?;
    let recs: Vec<Rec> = domain_records(&state.records, &org, &id)
        .await?
        .iter()
        .map(Rec::from_record)
        .collect();
    let name = text(&d.values, "domain").unwrap_or_default();
    Ok(Json(
        json!({ "domains": list, "domain": { "id": id, "domain": name }, "compare": dns::compare(&recs, &name) }),
    ))
}

#[derive(Deserialize)]
struct SyncInput {
    domain: String,
    #[serde(rename = "type")]
    kind: String,
    name: String,
}

/// A domain with its DNS records, as they are stored and as they are compared.
struct Zone {
    id: String,
    name: String,
    all: Vec<RecordView>,
    recs: Vec<Rec>,
}

async fn zone(records: &Records, org: &str, id: &str) -> ApiResult<Zone> {
    let d = live_record(records, org, "domains", id, "Domain not found").await?;
    let all = domain_records(records, org, &d.id).await?;
    Ok(Zone {
        name: text(&d.values, "domain").unwrap_or_default(),
        recs: all.iter().map(Rec::from_record).collect(),
        id: d.id,
        all,
    })
}

/// How many staging records were written over, added and removed.
#[derive(Default, Serialize)]
struct Synced {
    updated: usize,
    created: usize,
    removed: usize,
}

/// Makes one host's staging records hold exactly production's values.
async fn sync_pair(
    records: &Records,
    org: &str,
    zone: &Zone,
    pair: &Pair,
    email: &str,
) -> ApiResult<Synced> {
    let staging: Vec<Rec> = zone
        .recs
        .iter()
        .filter(|r| r.kind == pair.kind && r.name == pair.staging_name)
        .cloned()
        .collect();
    let plan = dns::sync_plan(pair, &staging);
    let actor = Actor::person(email);
    for (id, value) in &plan.update {
        if let Some(r) = zone.all.iter().find(|r| &r.id == id) {
            let mut changes = Map::new();
            changes.insert("value".into(), json!(value));
            set(records, org, "dns-records", r, changes, email).await?;
        }
    }
    for value in &plan.create {
        let mut v = Map::new();
        v.insert("domain".into(), json!(zone.id));
        v.insert("type".into(), json!(pair.kind.to_lowercase()));
        v.insert("name".into(), json!(pair.staging_name));
        v.insert("value".into(), json!(value));
        if let Some(ttl) = pair.ttl {
            v.insert("ttl".into(), json!(ttl));
        }
        records.create(org, "dns-records", &v, None, &actor).await?;
    }
    for id in &plan.remove {
        records
            .set_deleted(org, "dns-records", id, true, None, &actor)
            .await?;
    }
    Ok(Synced {
        updated: plan.update.len(),
        created: plan.create.len(),
        removed: plan.remove.len(),
    })
}

async fn sync_staging(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SyncInput>,
) -> ApiResult<Json<Synced>> {
    let user = platform(&state, &headers, &org).await?;
    let zone = zone(&state.records, &org, &input.domain).await?;
    let kind = input.kind.to_uppercase();
    let name = input.name.trim().to_lowercase();
    let pair = dns::host_pairs(&zone.recs, &zone.name)
        .into_iter()
        .find(|p| p.kind == kind && p.name == name)
        .ok_or_else(|| ApiError::not_found("That host has no records to compare."))?;
    if !pair.fixable {
        return Err(refuse(
            "Production has no record for this host, so there is nothing to copy to staging.",
        ));
    }
    sync_pair(&state.records, &org, &zone, &pair, &user.email)
        .await
        .map(Json)
}

#[derive(Deserialize)]
struct SyncAll {
    domain: String,
}

/// Every host of a domain that production has and staging lacks or holds otherwise.
async fn sync_all(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SyncAll>,
) -> ApiResult<Json<Value>> {
    let user = platform(&state, &headers, &org).await?;
    let zone = zone(&state.records, &org, &input.domain).await?;
    let pairs: Vec<Pair> = dns::host_pairs(&zone.recs, &zone.name)
        .into_iter()
        .filter(|p| p.fixable && p.state != PairState::Matched)
        .collect();
    for pair in &pairs {
        sync_pair(&state.records, &org, &zone, pair, &user.email).await?;
    }
    Ok(Json(json!({ "hosts": pairs.len() })))
}

async fn port_map(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    platform(&state, &headers, &org).await?;
    let names: BTreeMap<String, String> = every(&state.records, &org, "domains")
        .await?
        .iter()
        .filter_map(|d| Some((d.id.clone(), text(&d.values, "domain")?)))
        .collect();
    let recs = every(&state.records, &org, "dns-records").await?;
    Ok(Json(json!({ "routes": dns::routes(&recs, &names) })))
}

// ---- Rate limits ----

async fn rules_of(records: &Records, org: &str) -> ApiResult<Vec<Rule>> {
    Ok(every(records, org, RULES)
        .await?
        .iter()
        .map(Rule::from_record)
        .collect())
}

async fn create_rule(
    State(state): State<AppState>,
    Extension(live): Extension<Live>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<RuleInput>,
) -> ApiResult<Response> {
    let user = platform(&state, &headers, &org).await?;
    let values = ratelimit::check_rule(&input).map_err(ApiError::invalid)?;
    let made = state
        .records
        .create(&org, RULES, &values, None, &Actor::person(&user.email))
        .await?;
    limits::changed(&state.records, &live, &org).await;
    Ok(created("rule", &made))
}

async fn update_rule(
    State(state): State<AppState>,
    Extension(live): Extension<Live>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Versioned<RuleInput>>,
) -> ApiResult<Json<Value>> {
    let user = platform(&state, &headers, &org).await?;
    let current = live_record(&state.records, &org, RULES, &id, "Rule not found").await?;
    let values = ratelimit::check_rule(&body.input).map_err(ApiError::invalid)?;
    let saved = write(
        &state.records,
        &org,
        RULES,
        &current,
        &values,
        body.version,
        &user.email,
    )
    .await?;
    limits::changed(&state.records, &live, &org).await;
    Ok(Json(json!({ "rule": view(&saved) })))
}

async fn test_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(req): Json<Request>,
) -> ApiResult<Json<Value>> {
    platform(&state, &headers, &org).await?;
    let global = settings::global(&all_settings(&state, &org).await?);
    let rules = rules_of(&state.records, &org).await?;
    Ok(Json(ratelimit::decide(&global, &rules, &req)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SimulateInput {
    rule_id: String,
    offsets: Vec<i64>,
}

const MAX_STEPS: usize = 500;

async fn simulate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SimulateInput>,
) -> ApiResult<Json<Value>> {
    platform(&state, &headers, &org).await?;
    if input.offsets.is_empty() || input.offsets.len() > MAX_STEPS {
        return Err(field_error(
            "offsets",
            format!("Send from 1 to {MAX_STEPS} request times."),
        ));
    }
    if input.offsets.iter().any(|o| !(0..=86_400_000).contains(o)) {
        return Err(field_error(
            "offsets",
            "Request times run from 0 to 86400000 ms after the first.",
        ));
    }
    let r = live_record(
        &state.records,
        &org,
        RULES,
        &input.rule_id,
        "Rule not found",
    )
    .await?;
    let rule = Rule::from_record(&r);
    let global = settings::global(&all_settings(&state, &org).await?);
    let mut offsets = input.offsets;
    offsets.sort_unstable();
    let monitor = global.monitor_only || rule.mode == "monitor";
    // The first request lands at the start of a window, so a fixed window reads the same every run.
    let window = rule.window_seconds.max(1) * 1000;
    let start = now_ms().div_euclid(window) * window;
    let steps = ratelimit::simulate(&rule, start, &offsets, monitor);
    let allowed = steps.iter().filter(|s| s.allowed).count();
    Ok(Json(
        json!({ "monitor": monitor, "allowed": allowed, "refused": steps.len() - allowed, "steps": steps }),
    ))
}

// ---- Settings ----

/// The settings `user` sees: the platform team's sections are left out for everyone else.
async fn shown_settings(state: &AppState, org: &str, user: &User) -> ApiResult<Map<String, Value>> {
    let mut all = all_settings(state, org).await?;
    all.retain(|section, _| user.admin || !settings::PLATFORM.contains(&section.as_str()));
    Ok(all)
}

async fn get_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (user, access) = member(&state, &headers, &org).await?;
    Ok(Json(
        json!({ "settings": shown_settings(&state, &org, &user).await?, "canManage": can_manage(&user, &access) }),
    ))
}

async fn put_settings(
    State(state): State<AppState>,
    Extension(live): Extension<Live>,
    headers: HeaderMap,
    Path((org, section)): Path<(String, String)>,
    Json(input): Json<Value>,
) -> ApiResult<Json<Value>> {
    let user = manager(&state, &headers, &org).await?;
    if !settings::SECTIONS.contains(&section.as_str()) {
        return Err(ApiError::not_found("There is no such settings section."));
    }
    if !user.admin && settings::PLATFORM.contains(&section.as_str()) {
        return Err(ApiError::forbidden(
            "Only dashapp's platform team changes these settings.",
        ));
    }
    if section == "builds" {
        crate::builds::save(&state.records, &org, &user.email, &input).await?;
        return Ok(Json(
            json!({ "settings": shown_settings(&state, &org, &user).await? }),
        ));
    }
    let value = settings::check(&section, &input).map_err(ApiError::invalid)?;
    let place = if settings::SERVER.contains(&section.as_str()) {
        settings::SERVER_PLACE
    } else {
        &org
    };
    let before = all_settings(&state, &org).await?;
    store::save_section(&state.records.db, place, &section, &value, &user.email).await?;
    if settings::SERVER.contains(&section.as_str()) {
        let what = settings::changes(&section, &before[&section], &value);
        let thing = format!("settings:{section}");
        crate::trail::note(&state.records, place, &thing, &what, &user.email).await?;
    }
    if section == crate::notetaker::SECTION {
        crate::notetaker::tell(&state.records, true).await?;
    }
    if section == crate::signinlength::SECTION {
        crate::signinlength::tell(&state.records).await?;
    }
    limits::changed(&state.records, &live, &org).await;
    Ok(Json(
        json!({ "settings": shown_settings(&state, &org, &user).await? }),
    ))
}

// ---- Backups ----

const BACKUPS: &str = "backups";

fn started(r: &RecordView) -> Option<i64> {
    text(&r.values, "startedAt").as_deref().and_then(parse)
}

fn to_expire(backups: &[RecordView], keep: usize) -> Vec<String> {
    let done: Vec<(String, i64)> = backups
        .iter()
        .filter(|r| text(&r.values, "kind").as_deref() == Some("scheduled"))
        .filter(|r| text(&r.values, "status").as_deref() == Some("completed"))
        .filter_map(|r| Some((r.id.clone(), started(r)?)))
        .collect();
    schedule::prune(&done, keep)
}

async fn backup_summary(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    platform(&state, &headers, &org).await?;
    let (sched, keep) = settings::backup_schedule(&all_settings(&state, &org).await?);
    let backups = every(&state.records, &org, BACKUPS).await?;
    let now = now_ms();
    let last_run = backups
        .iter()
        .filter(|r| text(&r.values, "kind").as_deref() == Some("scheduled"))
        .filter(|r| text(&r.values, "status").as_deref() != Some("failed"))
        .filter_map(started)
        .max();
    let mut by_status: BTreeMap<String, i64> = BTreeMap::new();
    let mut size = 0.0;
    for r in &backups {
        *by_status
            .entry(text(&r.values, "status").unwrap_or_default())
            .or_default() += 1;
        if text(&r.values, "status").as_deref() == Some("completed") {
            size += crate::clock::number(&r.values, "sizeMb").unwrap_or(0.0);
        }
    }
    Ok(Json(json!({
        "enabled": sched.enabled,
        "lastRunAt": last_run.map(format),
        "lastDueAt": schedule::last_due_at(&sched, now).map(format),
        "nextRunAt": schedule::next_run_at(&sched, now).map(format),
        "due": schedule::is_due(&sched, last_run, now),
        "keepLast": keep,
        "toExpire": to_expire(&backups, keep).len(),
        "byStatus": by_status,
        "completedSizeMb": size,
        "canManage": true,
    })))
}

/// Marks the finished scheduled backups beyond the newest `keepLast` as expired; manual and uploaded ones stay.
async fn prune_backups(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = platform(&state, &headers, &org).await?;
    let (_, keep) = settings::backup_schedule(&all_settings(&state, &org).await?);
    let backups = every(&state.records, &org, BACKUPS).await?;
    let ids = to_expire(&backups, keep);
    for id in &ids {
        if let Some(r) = backups.iter().find(|r| &r.id == id) {
            let mut changes = Map::new();
            changes.insert("status".into(), json!("expired"));
            set(&state.records, &org, BACKUPS, r, changes, &user.email).await?;
        }
    }
    Ok(Json(json!({ "expired": ids.len() })))
}

// ---- Runtime health ----

#[derive(Deserialize)]
struct HoursQuery {
    hours: Option<String>,
}

/// What broke in DashApp's own portals in the last days.
async fn own_errors(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    platform(&state, &headers, &org).await?;
    let days = q.get("days").and_then(|d| d.parse().ok()).unwrap_or(7);
    let v = crate::own_errors::overview(&state.records, days).await?;
    Ok(Json(v))
}

/// How the scheduled jobs of DashApp's own portals are doing.
async fn scheduled_jobs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    platform(&state, &headers, &org).await?;
    let days = q.get("days").and_then(|d| d.parse().ok()).unwrap_or(7);
    Ok(Json(crate::jobs::overview(&state.records, days).await?))
}

#[derive(Deserialize)]
struct JobQuery {
    id: String,
}

/// Runs one of them at once.
async fn run_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(q): Json<JobQuery>,
) -> ApiResult<Json<Value>> {
    let user = platform(&state, &headers, &org).await?;
    Ok(Json(
        crate::jobs::run_now(&state.records, &org, &q.id, &user.email).await?,
    ))
}

async fn runtime_health(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HoursQuery>,
) -> ApiResult<Json<Value>> {
    platform(&state, &headers, &org).await?;
    let hours = runtime::clamp_hours(q.hours.as_deref());
    let events: Vec<Event> = every(&state.records, &org, "runtime-errors")
        .await?
        .iter()
        .filter_map(Event::from_record)
        .collect();
    let releases = every(&state.records, &org, "releases").await?;
    Ok(Json(runtime::overview(&events, &releases, now_ms(), hours)))
}

#[derive(Deserialize)]
struct FailuresQuery {
    hours: Option<String>,
    page: Option<String>,
    operation: Option<String>,
}

/// The failures of one page or operation in the window: each message with how often and when, and the latest ones whole.
async fn route_failures(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<FailuresQuery>,
) -> ApiResult<Json<Value>> {
    platform(&state, &headers, &org).await?;
    let (key, wanted) = match (q.page, q.operation) {
        (Some(p), _) => ("page", p),
        (None, Some(o)) => ("operation", o),
        (None, None) => return Err(field_error("page", "Say which page or operation.")),
    };
    let since = now_ms() - runtime::clamp_hours(q.hours.as_deref()) * crate::clock::HOUR_MS;
    let mut matching = Map::new();
    matching.insert(key.into(), json!(wanted));
    let rows = state.records.all(&org, "runtime-errors", &matching).await?;
    Ok(Json(runtime::failures(rows, since)))
}

// ---- Package updates ----

fn grade(r: &RecordView) -> packages::UpdateType {
    packages::update_type(
        &text(&r.values, "range").unwrap_or_default(),
        text(&r.values, "latest").as_deref(),
    )
}

async fn package_report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    platform(&state, &headers, &org).await?;
    let rs = every(&state.records, &org, PACKAGES).await?;
    let mut counts: BTreeMap<&str, i64> = BTreeMap::new();
    let mut projects: BTreeMap<String, (i64, i64, i64)> = BTreeMap::new();
    let mut items = Vec::new();
    for r in &rs {
        let g = grade(r);
        *counts.entry(g.value()).or_default() += 1;
        let p = projects
            .entry(text(&r.values, "project").unwrap_or_default())
            .or_default();
        p.0 += 1;
        if g.outdated() {
            p.1 += 1;
        }
        if g == packages::UpdateType::Major {
            p.2 += 1;
        }
        let mut v = view(r);
        v["grade"] = json!(g.value());
        v["stale"] = json!(text(&r.values, "updateType").as_deref() != Some(g.value()));
        items.push(v);
    }
    Ok(Json(json!({
        "counts": counts,
        "projects": projects.into_iter().map(|(project, (total, outdated, major))| json!({ "project": project, "total": total, "outdated": outdated, "major": major })).collect::<Vec<_>>(),
        "drift": upkeep::drift(&rs),
        "items": items,
    })))
}

#[derive(Deserialize)]
struct CheckInput {
    range: String,
    latest: Option<String>,
}

async fn check_package(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<CheckInput>,
) -> ApiResult<Json<Value>> {
    platform(&state, &headers, &org).await?;
    let g = packages::update_type(&input.range, input.latest.as_deref());
    Ok(Json(
        json!({ "updateType": g.value(), "registry": packages::is_registry_range(input.range.trim()) }),
    ))
}

// ---- Environments ----

/// Every key by service, with each environment's cell: whether it is set and required. Values never leave the
/// servers, so there are none to show.
pub fn environment_matrix(keys: &[RecordView]) -> Value {
    let mut rows: BTreeMap<(String, String), Map<String, Value>> = BTreeMap::new();
    let mut missing = 0;
    for k in keys {
        let (Some(name), Some(env)) = (text(&k.values, "name"), text(&k.values, "environment"))
        else {
            continue;
        };
        let service = text(&k.values, "service").unwrap_or_default();
        // The keys of outside services are managed in Integrations: they never count as missing.
        let outside = envkeys::managed(&name);
        let (present, required) = (
            flag(&k.values, "present"),
            flag(&k.values, "required") && !outside,
        );
        if required && !present {
            missing += 1;
        }
        rows.entry((service, name)).or_default().insert(
            env,
            json!({ "id": k.id, "present": present, "required": required, "managed": outside, "secret": flag(&k.values, "secret"), "rotatedOn": text(&k.values, "rotatedOn") }),
        );
    }
    let services: Vec<String> = {
        let mut s: Vec<String> = rows.keys().map(|(s, _)| s.clone()).collect();
        s.dedup();
        s
    };
    json!({
        "environments": flags::ENVIRONMENTS,
        "services": services,
        "missing": missing,
        "rows": rows.into_iter().map(|((service, name), cells)| json!({ "service": service, "name": name, "cells": cells })).collect::<Vec<_>>(),
    })
}

async fn environments(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    platform(&state, &headers, &org).await?;
    let keys = every(&state.records, &org, "env-keys").await?;
    Ok(Json(environment_matrix(&keys)))
}

// ---- Table API ----

async fn token_info(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    Ok(Json(
        store::token_info(&state.records.db, &org, &user.email).await?,
    ))
}

async fn rotate_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let token = store::rotate(&state.records.db, &org, &user.email).await?;
    let mut info = store::token_info(&state.records.db, &org, &user.email).await?;
    info["token"] = json!(token);
    Ok(Json(info))
}

async fn revoke_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    store::revoke(&state.records.db, &org, &user.email).await?;
    Ok(Json(
        store::token_info(&state.records.db, &org, &user.email).await?,
    ))
}

/// One page of a module's records for whoever owns the token, read exactly as they would see it themselves: a
/// token whose owner has left the organization (or this portal) opens nothing.
async fn table_api(
    State(state): State<AppState>,
    Path((org, module)): Path<(String, String)>,
    Query(mut q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let denied = || {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            "The token is missing, revoked or not for this organization.",
        )
    };
    let token = q.remove("token").ok_or_else(denied)?;
    let email = store::token_owner(&state.records.db, &org, token.trim())
        .await?
        .ok_or_else(denied)?;
    let user = User {
        email: email.clone(),
        name: String::new(),
        admin: false,
    };
    let access = portal_engine::tenancy::access(
        &state.records.db,
        &user,
        &state.records.def.id,
        &org,
        &catalog().ids(),
    )
    .await
    .map_err(|e| ApiError::internal(&e))?
    .ok_or_else(denied)?;
    let m = state.records.module(&module)?;
    if state.records.def.admin_only(&module) {
        return Err(ApiError::forbidden("This is for dashapp's platform team."));
    }
    let mut lq = list_query(&q)?;
    if m.owner.is_some() && limited(&user, &access) {
        lq.owner = Some(email);
    }
    let (items, total) = state.records.list(&org, &module, &lq).await?;
    Ok(Json(
        json!({ "items": views(&items), "total": total, "page": lq.page, "pageSize": lq.page_size }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(values: Value) -> RecordView {
        RecordView {
            id: values["id"].as_str().unwrap_or("r").into(),
            values: values.as_object().cloned().unwrap_or_default(),
            created_at: String::new(),
            updated_at: String::new(),
            created_by: String::new(),
            updated_by: String::new(),
            version: 1,
            deleted_at: None,
            source: None,
            refs: Map::new(),
        }
    }

    #[test]
    fn the_environment_matrix_lists_names_and_counts_missing_keys() {
        let keys = vec![
            rec(
                json!({ "id": "1", "name": "DATABASE_URL", "environment": "production", "service": "api", "present": true, "required": true }),
            ),
            rec(
                json!({ "id": "2", "name": "DATABASE_URL", "environment": "staging", "service": "api", "present": false, "required": true }),
            ),
            rec(
                json!({ "id": "3", "name": "SENTRY_DSN", "environment": "production", "service": "web", "present": false, "required": false }),
            ),
        ];
        let m = environment_matrix(&keys);
        assert_eq!(m["missing"], 1);
        assert_eq!(m["services"], json!(["api", "web"]));
        assert_eq!(m["rows"][0]["name"], "DATABASE_URL");
        assert_eq!(m["rows"][0]["cells"]["staging"]["present"], false);
        assert!(m["rows"][0]["cells"].get("development").is_none());
        assert!(!m.to_string().contains("value"));
    }

    #[test]
    fn only_finished_scheduled_backups_beyond_keep_last_expire() {
        let b = |id: &str, kind: &str, status: &str, day: u32| {
            rec(
                json!({ "id": id, "kind": kind, "status": status, "startedAt": format!("2026-12-{day:02}T03:00:00Z") }),
            )
        };
        let backups = vec![
            b("s1", "scheduled", "completed", 1),
            b("s2", "scheduled", "completed", 2),
            b("s3", "scheduled", "completed", 3),
            b("s4", "scheduled", "failed", 4),
            b("m1", "manual", "completed", 1),
            b("u1", "uploaded", "completed", 1),
        ];
        assert_eq!(to_expire(&backups, 2), vec!["s1".to_owned()]);
        assert!(to_expire(&backups, 5).is_empty());
    }
}
