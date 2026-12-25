//! Custom roles: their details, what they open in each portal, who holds them, and the history of all of it. Every
//! change is written to `role-history`, and nobody gives more to a role they hold themselves (owners open everything
//! already, so this holds back admins).

use crate::access::{self, Rank};
use crate::people::{self, Caller};
use crate::rbac;
use crate::routes::{
    RecordInput, Versioned, answer, conflict_of, invalid, live, member, save, str_of,
};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const HISTORY: &str = "role-history";
pub type Matrix = BTreeMap<String, String>;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/admin/roles", post(create))
        .route("/o/{org}/admin/roles/{id}", put(update).delete(delete))
        .route(
            "/o/{org}/admin/roles/{id}/permissions",
            put(save_permissions),
        )
        .route("/o/{org}/admin/roles/{id}/about", get(about_role))
        .route("/o/{org}/admin/access", get(access_of))
}

// ---- Rules and history ----

fn archived(values: &Map<String, Value>) -> bool {
    str_of(values, "status") == "archived"
}

fn system(values: &Map<String, Value>) -> bool {
    values.get("system").and_then(Value::as_bool) == Some(true)
}

/// What a role with these values opens now: an archived one opens nothing.
pub fn opens(values: &Map<String, Value>) -> Matrix {
    if archived(values) {
        Matrix::new()
    } else {
        rbac::parse(values.get("permissions"))
    }
}

/// Does `after` open more than `before` in any portal?
fn raises(before: &Matrix, after: &Matrix) -> bool {
    after.iter().any(|(portal, level)| {
        rbac::rank(level) > before.get(portal).map_or(0, |was| rbac::rank(was))
    })
}

/// Refuses an admin who would give more to a role they hold themselves.
async fn not_their_own(
    records: &Records,
    org: &str,
    who: &Caller,
    key: &str,
    before: &Matrix,
    after: &Matrix,
) -> ApiResult<()> {
    if matches!(who.rank, Rank::Platform | Rank::Owner) || !raises(before, after) {
        return Ok(());
    }
    if people::roles_of(records, org, &who.email)
        .await?
        .iter()
        .any(|held| held == key)
    {
        return Err(ApiError::forbidden(
            "You hold this role, so you cannot give it more. An owner has to do it.",
        ));
    }
    Ok(())
}

/// The portals whose level moved, as history lines (`portal:crm`).
fn level_moves(before: &Matrix, after: &Matrix) -> Vec<Value> {
    let portals: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    portals
        .into_iter()
        .filter_map(|p| {
            let level = |m: &Matrix| m.get(p).map_or(Value::Null, |l| json!(l));
            people::moved(&format!("portal:{p}"), level(before), level(after))
        })
        .collect()
}

/// Writes one line of the roles' history. Reasons are kept up to 500 characters.
async fn note(
    records: &Records,
    org: &str,
    who: &Caller,
    role: &Map<String, Value>,
    action: &str,
    changes: Vec<Value>,
    reason: &str,
) -> ApiResult<()> {
    let values = Map::from_iter([
        ("role".to_owned(), json!(str_of(role, "name"))),
        ("roleKey".to_owned(), json!(str_of(role, "key"))),
        ("action".to_owned(), json!(action)),
        (
            "changes".to_owned(),
            json!(Value::Array(changes).to_string()),
        ),
        ("reason".to_owned(), json!(reason)),
        ("changedBy".to_owned(), json!(people::address(&who.email))),
    ]);
    records
        .create(org, HISTORY, &values, None, &Actor::person(&who.email))
        .await
        .map(|_| ())
}

/// A reason may be left out on the pages; a given one has to fit.
fn why(reason: Option<&str>) -> ApiResult<String> {
    let reason = reason.unwrap_or_default().trim();
    if reason.is_empty() {
        return Ok(String::new());
    }
    access::reason(reason).map_err(invalid)
}

/// The values a person may give a role (its permissions change only through [`set_permissions`]).
fn details(input: &Map<String, Value>) -> Map<String, Value> {
    ["name", "key", "description", "status"]
        .iter()
        .filter_map(|k| input.get(*k).map(|v| ((*k).to_owned(), v.clone())))
        .collect()
}

// ---- Changes ----

fn matrix_values(matrix: &Matrix) -> [(String, Value); 2] {
    [
        (
            "permissions".to_owned(),
            json!(serde_json::to_string(matrix).unwrap_or_default()),
        ),
        ("permissionCount".to_owned(), json!(matrix.len())),
    ]
}

/// A new custom role: with no access until its permissions are saved, or with what the role `copy` opens.
pub async fn add(
    records: &Records,
    org: &str,
    who: &Caller,
    input: &Map<String, Value>,
    copy: Option<&str>,
    reason: Option<&str>,
) -> ApiResult<RecordView> {
    who.must_manage()?;
    let reason = why(reason)?;
    let matrix = match copy.filter(|id| !id.is_empty()) {
        Some(id) => rbac::parse(
            live(records, org, "roles", id)
                .await?
                .values
                .get("permissions"),
        ),
        None => Matrix::new(),
    };
    let mut values = details(input);
    values.insert("system".into(), json!(false));
    values.extend(matrix_values(&matrix));
    let none = Matrix::new();
    let key = str_of(&values, "key").to_owned();
    not_their_own(records, org, who, &key, &none, &opens(&values)).await?;
    let made = records
        .create(org, "roles", &values, None, &Actor::person(&who.email))
        .await?;
    let changes = level_moves(&none, &matrix);
    note(records, org, who, &made.values, "created", changes, &reason).await?;
    Ok(made)
}

/// A role's name, description and status. The key never changes; a system role keeps its name and stays active.
pub async fn edit(
    records: &Records,
    org: &str,
    who: &Caller,
    id: &str,
    input: &Map<String, Value>,
    version: Option<i64>,
    reason: Option<&str>,
) -> ApiResult<RecordView> {
    who.must_manage()?;
    let reason = why(reason)?;
    let current = live(records, org, "roles", id).await?;
    let mut set = details(input);
    set.remove("key");
    if system(&current.values) {
        set.remove("name");
        set.remove("status");
    }
    let mut next = current.values.clone();
    next.extend(set.clone());
    let key = str_of(&current.values, "key");
    let (before, after) = (opens(&current.values), opens(&next));
    not_their_own(records, org, who, key, &before, &after).await?;
    let version = version.unwrap_or(current.version);
    let saved = save(records, org, "roles", &current, set, version, &who.email).await?;
    let text = |v: &Map<String, Value>, k: &str| match str_of(v, k) {
        "" => Value::Null,
        s => json!(s),
    };
    let changes: Vec<Value> = ["name", "description", "status"]
        .iter()
        .filter_map(|k| people::moved(k, text(&current.values, k), text(&saved.values, k)))
        .collect();
    if !changes.is_empty() {
        let action = match (archived(&current.values), archived(&saved.values)) {
            (false, true) => "archived",
            (true, false) => "activated",
            _ => "details",
        };
        note(records, org, who, &saved.values, action, changes, &reason).await?;
    }
    Ok(saved)
}

/// What a role may do in each portal, instead of what it could before.
pub async fn set_permissions(
    records: &Records,
    org: &str,
    who: &Caller,
    id: &str,
    permissions: &Map<String, Value>,
    version: Option<i64>,
    reason: Option<&str>,
) -> ApiResult<RecordView> {
    who.must_manage()?;
    let reason = why(reason)?;
    let matrix = rbac::normalize(permissions, &catalog().ids()).map_err(invalid)?;
    let current = live(records, org, "roles", id).await?;
    let before = rbac::parse(current.values.get("permissions"));
    let key = str_of(&current.values, "key");
    not_their_own(records, org, who, key, &before, &matrix).await?;
    let set = Map::from_iter(matrix_values(&matrix));
    let version = version.unwrap_or(current.version);
    let saved = save(records, org, "roles", &current, set, version, &who.email).await?;
    let changes = level_moves(&before, &matrix);
    if !changes.is_empty() {
        let role = &saved.values;
        note(records, org, who, role, "permissions", changes, &reason).await?;
    }
    Ok(saved)
}

pub async fn remove(
    records: &Records,
    org: &str,
    who: &Caller,
    id: &str,
    version: Option<i64>,
    reason: Option<&str>,
) -> ApiResult<()> {
    who.must_manage()?;
    let reason = why(reason)?;
    let current = live(records, org, "roles", id).await?;
    if system(&current.values) {
        return Err(ApiError::forbidden("A system role cannot be deleted."));
    }
    match records
        .set_deleted(org, "roles", id, true, version, &Actor::person(&who.email))
        .await?
    {
        Outcome::Done(_) => {
            let before = rbac::parse(current.values.get("permissions"));
            let changes = level_moves(&before, &Matrix::new());
            let role = &current.values;
            note(records, org, who, role, "deleted", changes, &reason).await
        }
        Outcome::Conflict(c) => Err(conflict_of(&c)),
        Outcome::NotFound => Err(ApiError::not_found("That record no longer exists.")),
    }
}

// ---- Reads ----

/// Who holds a role, and its history, newest first. For owners and admins.
pub async fn about(records: &Records, org: &str, who: &Caller, id: &str) -> ApiResult<Value> {
    who.must_manage()?;
    let role = live(records, org, "roles", id).await?;
    let key = str_of(&role.values, "key");
    let all = people::list(records, org, who).await?;
    let holders: Vec<Value> = all["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| {
            p["roles"]
                .as_array()
                .is_some_and(|r| r.iter().any(|k| k == key))
        })
        .map(|p| json!({ "email": p["email"], "name": p["name"], "status": p["status"] }))
        .collect();
    let matching = Map::from_iter([("roleKey".to_owned(), json!(key))]);
    let mut rows = records.all(org, HISTORY, &matching).await?;
    rows.reverse();
    let history: Vec<Value> = rows
        .iter()
        .map(|r| {
            let changes: Value = serde_json::from_str(str_of(&r.values, "changes"))
                .unwrap_or_else(|_| json!([]));
            json!({ "id": r.id, "at": r.created_at, "action": r.values.get("action"), "by": r.values.get("changedBy"),
                "reason": r.values.get("reason"), "changes": changes })
        })
        .collect();
    Ok(json!({ "holders": holders, "history": history }))
}

// ---- Routes ----

#[derive(Deserialize)]
struct NewRole {
    values: Map<String, Value>,
    /// The role whose permissions the new one starts with.
    copy: Option<String>,
    reason: Option<String>,
}

async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<NewRole>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let records = &state.records;
    let (copy, reason) = (input.copy.as_deref(), input.reason.as_deref());
    let view = add(records, &org, &who, &input.values, copy, reason).await?;
    Ok((
        StatusCode::CREATED,
        Json(answer(records, &org, "roles", view).await?),
    ))
}

async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<RecordInput>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    who.must_manage()?;
    if input.version.is_none() {
        return Err(ApiError::bad_request("version is required."));
    }
    let records = &state.records;
    let reason = input.reason.as_deref();
    let view = edit(
        records,
        &org,
        &who,
        &id,
        &input.values,
        input.version,
        reason,
    )
    .await?;
    Ok(Json(answer(records, &org, "roles", view).await?))
}

#[derive(Deserialize)]
struct PermissionsInput {
    permissions: Map<String, Value>,
    version: i64,
    reason: Option<String>,
}

async fn save_permissions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<PermissionsInput>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let records = &state.records;
    let reason = input.reason.as_deref();
    let version = Some(input.version);
    let levels = &input.permissions;
    let view = set_permissions(records, &org, &who, &id, levels, version, reason).await?;
    Ok(Json(answer(records, &org, "roles", view).await?))
}

async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(q): Query<Versioned>,
) -> ApiResult<StatusCode> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    let reason = q.reason.as_deref();
    remove(&state.records, &org, &who, &id, q.version, reason).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn about_role(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let who = Caller::signed_in(&state, &headers, &org).await?;
    Ok(Json(about(&state.records, &org, &who, &id).await?))
}

#[derive(Deserialize)]
struct AccessQuery {
    keys: Option<String>,
}

/// The access a set of roles gives (`?keys=a,b`), per portal: what someone holding them may do.
async fn access_of(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<AccessQuery>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let wanted: Vec<String> = q
        .keys
        .unwrap_or_default()
        .split(',')
        .map(|k| k.trim().to_owned())
        .filter(|k| rbac::key_ok(k))
        .collect();
    let roles: Vec<Matrix> = state
        .records
        .all(&org, "roles", &Map::new())
        .await?
        .iter()
        .filter(|r| !archived(&r.values))
        .filter(|r| wanted.iter().any(|w| w == str_of(&r.values, "key")))
        .map(|r| rbac::parse(r.values.get("permissions")))
        .collect();
    let portals: Map<String, Value> = catalog()
        .ids()
        .into_iter()
        .map(|p| {
            let level = rbac::effective(&roles, &p);
            (p, json!(level))
        })
        .collect();
    Ok(Json(json!({ "roles": roles.len(), "portals": portals })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matrix(pairs: &[(&str, &str)]) -> Matrix {
        pairs
            .iter()
            .map(|(p, l)| ((*p).to_owned(), (*l).to_owned()))
            .collect()
    }

    #[test]
    fn knows_when_a_role_opens_more() {
        let now = matrix(&[("crm", "edit"), ("hr", "view")]);
        assert!(!raises(&now, &now));
        assert!(!raises(&now, &matrix(&[("crm", "view")])), "less is fine");
        assert!(raises(&now, &matrix(&[("crm", "manage")])));
        assert!(
            raises(&now, &matrix(&[("finance", "view")])),
            "a new portal"
        );
    }

    #[test]
    fn lists_only_the_levels_that_moved() {
        let moves = level_moves(
            &matrix(&[("crm", "edit"), ("hr", "view")]),
            &matrix(&[("crm", "edit"), ("finance", "manage")]),
        );
        assert_eq!(
            json!(moves),
            json!([
                { "field": "portal:finance", "before": null, "after": "manage" },
                { "field": "portal:hr", "before": "view", "after": null },
            ])
        );
    }

    #[test]
    fn an_archived_role_opens_nothing() {
        let role = json!({ "status": "archived", "permissions": "{\"crm\":\"edit\"}" });
        assert!(opens(role.as_object().unwrap()).is_empty());
    }
}
