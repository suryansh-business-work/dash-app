//! Connected AI apps and personal access tokens: one record each in `connections` (without any secret), next to the
//! grant every portal checks (`mcp_access::Grant`, same id).

use crate::store::{self, REFRESH, USED, coll, iso};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::auth::User;
use portal_engine::catalog::catalog;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::{AppState, limited, list_query};
use portal_engine::mcp_access::{self, Grant, OrgSettings, TOKEN_PREFIX};
use portal_engine::ratelimit::Limit;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::seal;
use portal_engine::tenancy::{self, OrgAccess};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

pub const MODULE: &str = "connections";
/// What ends a connection without a person doing it.
pub const PORTAL: &str = "mcp@dashapp";
/// How long a personal token may work, in days. None works forever.
pub const TOKEN_DAYS: [i64; 4] = [7, 30, 90, 365];
/// Personal tokens one person may have working in an organization.
const TOKENS_PER_PERSON: u64 = 20;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/mcp/connect", get(connect))
        .route("/o/{org}/mcp/connections", get(list))
        .route("/o/{org}/mcp/connections/{id}/revoke", post(revoke))
        .route("/o/{org}/mcp/tokens", post(make_token))
}

/// The person's membership of `org` as MCP counts it: a platform admin is nobody special here.
pub async fn membership(
    state: &AppState,
    user: &User,
    org: &str,
) -> ApiResult<Option<(User, OrgAccess)>> {
    let db = &state.records.db;
    let plain = mcp_access::plain_user(&state.auth, &user.email, &user.name);
    let ids = catalog().ids();
    // Any portal of theirs shows the membership; `portals` then lists all of them.
    let given = tenancy::members(db, org)
        .await?
        .into_iter()
        .find(|m| m.email == plain.email)
        .map(|m| m.portals)
        .unwrap_or_default();
    for portal in std::iter::once("mcp").chain(given.iter().map(String::as_str)) {
        if let Some(access) = tenancy::access(db, &plain, portal, org, &ids).await? {
            return Ok(Some((plain, access)));
        }
    }
    Ok(None)
}

/// Why `access` may not use AI apps in `portal`, if they may not.
pub fn problem(
    settings: &OrgSettings,
    portal: &str,
    member: Option<&(User, OrgAccess)>,
    org: &str,
) -> Option<String> {
    let name = catalog().app(portal).map_or(portal, |a| a.name.as_str());
    match member {
        None => Some(format!(
            "AI apps work only for members of {org}. Ask an owner to add you."
        )),
        Some((_, access)) if !access.portals.iter().any(|p| p == portal) => {
            Some(format!("You have no access to {name} in {}.", access.name))
        }
        Some((user, access)) => settings.problem(portal, access, user.admin),
    }
}

/// `GET /o/:org/mcp/connect`: the portals with their addresses, and which of them this person may connect.
async fn connect(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    let settings = mcp_access::settings(&state.records.db, &org).await?;
    let member = membership(&state, &user, &org).await?;
    let portals: Vec<Value> = catalog()
        .apps
        .iter()
        .filter(|a| access.portals.contains(&a.id))
        .map(|a| {
            json!({ "id": a.id, "name": a.name, "summary": a.summary,
                "url": mcp_access::resource(&state.cfg, &a.id),
                "problem": problem(&settings, &a.id, member.as_ref(), &access.name) })
        })
        .collect();
    Ok(Json(
        json!({ "portals": portals, "readOnly": settings.read_only, "days": TOKEN_DAYS }),
    ))
}

pub struct New<'a> {
    pub org: &'a str,
    pub user: &'a User,
    pub name: &'a str,
    pub portals: Vec<String>,
    pub write: bool,
    /// Of a personal token; an AI app has none.
    pub hash: Option<String>,
    pub expires_at: DateTime,
    pub returns_to: Option<&'a str>,
}

/// Makes a connection: its record, and the grant every portal hears about.
pub async fn open(records: &Records, n: New<'_>) -> ApiResult<(RecordView, Grant)> {
    let Value::Object(mut values) = json!({
        "name": n.name, "kind": if n.hash.is_some() { "token" } else { "app" }, "person": n.user.email,
        "portals": n.portals, "access": if n.write { "write" } else { "read" }, "status": "active",
        "expiresAt": iso(n.expires_at),
    }) else {
        unreachable!("an object")
    };
    if let Some(to) = n.returns_to {
        values.insert("returnsTo".into(), json!(to));
    }
    let actor = Actor::person(&n.user.email);
    let record = records.create(n.org, MODULE, &values, None, &actor).await?;
    let grant = Grant {
        id: record.id.clone(),
        org: n.org.to_owned(),
        email: n.user.email.clone(),
        name: n.user.name.clone(),
        client: n.name.to_owned(),
        portals: n.portals,
        write: n.write,
        hash: n.hash,
        expires_at: n.expires_at.timestamp_millis(),
        revoked: false,
        version: 1,
    };
    if let Err(e) = mcp_access::publish(records, json!({ "grants": [grant] })).await {
        // No grant, no connection: do not list one that cannot work.
        let _ = records
            .set_deleted(n.org, MODULE, &record.id, true, None, &actor)
            .await;
        return Err(ApiError::internal(&e));
    }
    Ok((record, grant))
}

/// How a connection ended.
#[derive(Debug, Clone, Copy)]
pub struct End<'a> {
    /// `revoked` or `expired`.
    pub status: &'a str,
    pub by: &'a str,
    pub why: &'a str,
}

/// Ends a connection or token everywhere: first the grant (every portal stops believing it), then its refresh tokens,
/// then the record people see. Answers the record as it is now; ending twice changes nothing.
pub async fn end(
    records: &Records,
    org: &str,
    id: &str,
    how: End<'_>,
) -> ApiResult<Option<RecordView>> {
    let db = &records.db;
    if let Some(mut g) = mcp_access::grant(db, id)
        .await?
        .filter(|g| g.org == org && !g.revoked)
    {
        g.revoked = true;
        g.version += 1;
        mcp_access::publish(records, json!({ "grants": [g] }))
            .await
            .map_err(|e| ApiError::internal(&e))?;
    }
    coll(db, REFRESH).delete_many(doc! { "grant": id }).await?;
    set_ended(records, org, MODULE, id, how, &["active"]).await
}

/// Marks a record of `module` as ended while its status is one of `open`: who ended it and why. A record that has
/// ended already is answered as it is.
pub async fn set_ended(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    how: End<'_>,
    open: &[&str],
) -> ApiResult<Option<RecordView>> {
    for _ in 0..5 {
        let Some(r) = records
            .get(org, module, id)
            .await?
            .filter(|r| r.deleted_at.is_none())
        else {
            return Ok(None);
        };
        if !open
            .iter()
            .any(|s| r.values.get("status") == Some(&json!(s)))
        {
            return Ok(Some(r));
        }
        let mut values = r.values.clone();
        values.insert("status".into(), json!(how.status));
        values.insert("endedBy".into(), json!(how.by));
        values.insert("endedWhy".into(), json!(how.why));
        match records
            .update(org, module, id, &values, r.version, &Actor::person(how.by))
            .await?
        {
            Outcome::Done(r) => return Ok(Some(r)),
            Outcome::NotFound => return Ok(None),
            Outcome::Conflict(_) => {}
        }
    }
    Err(ApiError::new(
        StatusCode::CONFLICT,
        "The connection no longer works, but its row is busy. Reload the page.",
    ))
}

/// Ends every connection of a person, or of the whole organization.
pub async fn end_all(
    records: &Records,
    org: &str,
    email: Option<&str>,
    why: &str,
) -> Result<(), String> {
    let grants = mcp_access::grants(&records.db)
        .await
        .map_err(|e| e.to_string())?;
    for g in grants.iter().filter(|g| {
        g.org == org && !g.revoked && email.is_none_or(|e| g.email.eq_ignore_ascii_case(e))
    }) {
        let how = End {
            status: "revoked",
            by: PORTAL,
            why,
        };
        end(records, org, &g.id, how).await.map_err(|e| e.message)?;
    }
    Ok(())
}

/// Every hour: connections past their end are marked so, an AI app that has not asked for a new token in a month is
/// forgotten, and so are registrations nobody signed in with.
pub async fn tidy(records: &Records) -> Result<(), String> {
    let db = &records.db;
    let fail = |e: mongodb::error::Error| e.to_string();
    let active: Vec<Document> = records
        .coll(MODULE)
        .find(doc! { "values.status": "active", "deletedAt": null })
        .projection(doc! { "orgId": 1, "values.kind": 1, "values.expiresAt": 1 })
        .await
        .map_err(fail)?
        .try_collect()
        .await
        .map_err(fail)?;
    let now = iso(DateTime::now());
    for d in &active {
        let (Ok(org), Ok(id), Ok(values)) = (
            d.get_str("orgId"),
            d.get_str("_id"),
            d.get_document("values"),
        ) else {
            continue;
        };
        let over = values.get_str("expiresAt").is_ok_and(|at| *at <= *now);
        let idle = !over
            && values.get_str("kind") == Ok("app")
            && coll(db, REFRESH)
                .find_one(doc! { "grant": id, "usedAt": null, "expiresAt": { "$gt": DateTime::now() } })
                .await
                .map_err(fail)?
                .is_none()
            // One that was just made gets its refresh token a moment later.
            && !recent(records, org, id).await?;
        if over || idle {
            let how = End {
                status: "expired",
                by: PORTAL,
                why: if over {
                    "Its time was over."
                } else {
                    "It was not used for 30 days."
                },
            };
            end(records, org, id, how).await.map_err(|e| e.message)?;
        }
    }
    let day_ago = DateTime::from_millis(store::now_ms() - 86_400_000);
    let long_ago = DateTime::from_millis(store::now_ms() - 120 * 86_400_000);
    coll(db, store::CLIENTS)
        .delete_many(doc! { "$or": [
            { "usedAt": null, "createdAt": { "$lt": day_ago } },
            { "usedAt": { "$lt": long_ago } },
        ] })
        .await
        .map_err(fail)?;
    Ok(())
}

async fn recent(records: &Records, org: &str, id: &str) -> Result<bool, String> {
    let r = records.get(org, MODULE, id).await.map_err(|e| e.message)?;
    let limit = iso(DateTime::from_millis(store::now_ms() - 3_600_000));
    Ok(r.is_some_and(|r| r.created_at > limit))
}

/// The rows as the pages and MCP tools show them, with when each was last used.
pub async fn rows(state: &AppState, items: &[RecordView], me: &str) -> ApiResult<Vec<Value>> {
    let ids: Vec<&str> = items.iter().map(|r| r.id.as_str()).collect();
    let used: Vec<Document> = coll(&state.records.db, USED)
        .find(doc! { "_id": { "$in": ids } })
        .await?
        .try_collect()
        .await?;
    let used: HashMap<&str, String> = used
        .iter()
        .filter_map(|d| Some((d.get_str("_id").ok()?, iso(*d.get_datetime("at").ok()?))))
        .collect();
    Ok(items
        .iter()
        .map(|r| {
            let mut row = r.values.clone();
            row.insert("id".into(), json!(r.id));
            row.insert("createdAt".into(), json!(r.created_at));
            row.insert("lastUsedAt".into(), json!(used.get(r.id.as_str())));
            let owner = r.values.get("person").or_else(|| r.values.get("sharedBy"));
            row.insert(
                "mine".into(),
                json!(owner.and_then(Value::as_str) == Some(me)),
            );
            Value::Object(row)
        })
        .collect())
}

/// `GET /o/:org/mcp/connections?q=&page=&pageSize=&f.kind=&f.status=&mine=1`: a member sees their own, owners and
/// admins everyone's.
async fn list(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    listing(&state, &org, &headers, &q, MODULE).await
}

/// The list of `module` (connections or shared connectors) as `list` answers it.
pub async fn listing(
    state: &AppState,
    org: &str,
    headers: &HeaderMap,
    q: &HashMap<String, String>,
    module: &str,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(headers, org).await?;
    let all = !limited(&user, &access);
    let mut query = list_query(q)?;
    query.owner = (!all || q.contains_key("mine")).then(|| user.email.clone());
    let (items, total) = state.records.list(org, module, &query).await?;
    Ok(Json(
        json!({ "items": rows(state, &items, &user.email).await?, "total": total, "all": all }),
    ))
}

/// The connection, if `user` may end it: their own, or any for owners and admins.
pub async fn theirs(
    records: &Records,
    org: &str,
    id: &str,
    email: &str,
    all: bool,
) -> ApiResult<RecordView> {
    owned(records, (MODULE, "person"), org, id, email, all).await
}

/// A record of `(module, owner field)` that `email` may end: their own, or any when `all`.
pub async fn owned(
    records: &Records,
    (module, owner): (&str, &str),
    org: &str,
    id: &str,
    email: &str,
    all: bool,
) -> ApiResult<RecordView> {
    records
        .get(org, module, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .filter(|r| all || r.values.get(owner).and_then(Value::as_str) == Some(email))
        .ok_or_else(|| ApiError::not_found("No such connection."))
}

async fn revoke(
    State(state): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    theirs(
        &state.records,
        &org,
        &id,
        &user.email,
        !limited(&user, &access),
    )
    .await?;
    let how = End {
        status: "revoked",
        by: &user.email,
        why: "Removed in the MCP portal.",
    };
    let ended = end(&state.records, &org, &id, how)
        .await?
        .ok_or_else(|| ApiError::not_found("No such connection."))?;
    let mut rows = rows(&state, &[ended], &user.email).await?;
    Ok(Json(rows.remove(0)))
}

#[derive(Debug, Deserialize)]
pub struct TokenBody {
    #[serde(default)]
    name: String,
    #[serde(default)]
    portals: Vec<String>,
    #[serde(default)]
    write: bool,
    #[serde(default)]
    days: i64,
}

/// `POST /o/:org/mcp/tokens`: a personal access token for the portals the person picked. The answer is the only time
/// the token is seen; only its hash is kept.
async fn make_token(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(body): Json<TokenBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (user, access) = state.org(&headers, &org).await?;
    let settings = mcp_access::settings(&state.records.db, &org).await?;
    let member = membership(&state, &user, &org).await?;
    let mut errors = FieldErrors::new();
    let name = crate::oauth::clean(&body.name, 60);
    if name.len() < 2 {
        errors.insert(
            "name".into(),
            "Say what the token is for, like \"Laptop scripts\".".into(),
        );
    }
    let mut portals = body.portals;
    portals.sort();
    portals.dedup();
    if portals.is_empty() {
        errors.insert("portals".into(), "Choose at least one portal.".into());
    } else if let Some(why) = portals.iter().find_map(|p| match catalog().app(p) {
        Some(_) => problem(&settings, p, member.as_ref(), &access.name),
        None => Some(format!("There is no portal {p}.")),
    }) {
        errors.insert("portals".into(), why);
    }
    if !TOKEN_DAYS.contains(&body.days) {
        errors.insert("days".into(), "Choose how long it works.".into());
    }
    if body.write && settings.read_only {
        errors.insert(
            "write".into(),
            format!("{} lets AI apps only read.", access.name),
        );
    }
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let (me, _) = member.ok_or_else(|| ApiError::forbidden("You are not a member here."))?;
    state.limiter.check(
        "mcp-tokens",
        None,
        &me.email,
        Limit {
            per_ip: 0,
            per_org: 30,
            window: Duration::from_secs(3600),
        },
    )?;
    let working = state
        .records
        .coll(MODULE)
        .count_documents(doc! { "orgId": &org, "deletedAt": null, "values.person": &me.email, "values.kind": "token", "values.status": "active" })
        .await?;
    if working >= TOKENS_PER_PERSON {
        return Err(ApiError::bad_request(format!(
            "You already have {TOKENS_PER_PERSON} tokens here. Remove one you no longer use."
        )));
    }
    let secret = format!("{TOKEN_PREFIX}{}", seal::token(32));
    let (record, _) = open(
        &state.records,
        New {
            org: &org,
            user: &me,
            name: &name,
            portals,
            write: body.write,
            hash: Some(mcp_access::hash(&secret)),
            expires_at: DateTime::from_millis(store::now_ms() + body.days * 86_400_000),
            returns_to: None,
        },
    )
    .await?;
    let mut rows = rows(&state, &[record], &me.email).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "connection": rows.remove(0), "token": secret })),
    ))
}
