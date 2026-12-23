//! Who may change which kind of connection, and the code asked before keys change or leave.
//!
//! Owners and admins manage every connection. They may also name members who manage one **group** of the
//! Connections page (Communications, Storage, Domain control ...), and nothing else. With **Ask for a code** on, a
//! change of keys, and a download of keys, asks for a code sent to the person's own email first.
//!
//! The code is made here, kept only as an HMAC under the portal's key, for ten minutes and five tries, and goes out
//! on the organization's own email connection. It is in no event, record or log, and works once.

use crate::adapters::{Options, Outbound};
use crate::providers;
use crate::routes::{Ext, can_manage};
use crate::webhooks::{expires, expiry};
use crate::{Integrations, dispatch, sends};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use mongodb::bson::{DateTime, Document, doc};
use mongodb::{Collection, Database};
use portal_engine::auth::User;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mail::escape;
use portal_engine::records::Records;
use portal_engine::tenancy::{self, OrgAccess};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

const RULES: &str = "_access";
const CODES: &str = "_step_codes";
const MINUTES: u64 = 10;
const TRIES: i64 = 5;
/// A new code may be asked for this often.
const WAIT_MS: i64 = 30_000;
/// The most people one group may be given to.
const MOST: usize = 20;

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/o/{org}/managers", get(show))
        .route("/o/{org}/managers/delegates/{group}", put(delegate))
        .route("/o/{org}/managers/step-up", put(step_up))
        .route("/o/{org}/managers/code", post(send_code))
        .layer(Extension(ext))
}

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    expires(db, CODES).await
}

fn rules(db: &Database) -> Collection<Document> {
    db.collection(RULES)
}

/// The group of the Connections page a slot sits in.
pub fn group_of(slot: &str) -> Option<&'static str> {
    providers::registry()
        .groups
        .iter()
        .find(|g| g.slots.iter().any(|s| s == slot))
        .map(|g| g.id.as_str())
}

/// What the organization decided: who has which group, and whether keys need a code.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Rules {
    pub delegates: BTreeMap<String, Vec<String>>,
    pub step_up: bool,
}

pub async fn load(db: &Database, org: &str) -> ApiResult<Rules> {
    let Some(d) = rules(db).find_one(doc! { "_id": org }).await? else {
        return Ok(Rules::default());
    };
    let mut delegates = BTreeMap::new();
    for (group, list) in d.get_document("delegates").into_iter().flatten() {
        let emails = list.as_array().into_iter().flatten();
        let emails: Vec<String> = emails
            .filter_map(|e| e.as_str().map(str::to_owned))
            .collect();
        if !emails.is_empty() {
            delegates.insert(group.clone(), emails);
        }
    }
    Ok(Rules {
        delegates,
        step_up: d.get_bool("stepUp").unwrap_or(false),
    })
}

/// The groups a person manages by being named for them.
pub fn groups_of(rules: &Rules, email: &str) -> Vec<String> {
    rules
        .delegates
        .iter()
        .filter(|(_, people)| people.iter().any(|p| p.eq_ignore_ascii_case(email)))
        .map(|(g, _)| g.clone())
        .collect()
}

/// The slots a person may change connections of: all of them for owners and admins.
pub async fn slots_of(
    state: &AppState,
    org: &str,
    user: &User,
    access: &OrgAccess,
) -> ApiResult<Vec<String>> {
    let reg = providers::registry();
    if can_manage(user, access) {
        return Ok(reg.slots.iter().map(|s| s.id.clone()).collect());
    }
    let mine = groups_of(&load(&state.records.db, org).await?, &user.email);
    Ok(reg
        .groups
        .iter()
        .filter(|g| mine.contains(&g.id))
        .flat_map(|g| g.slots.clone())
        .collect())
}

/// Owners and admins, or a member named for the slot's group.
pub async fn manager_of(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    slot: &str,
) -> ApiResult<(User, OrgAccess)> {
    let (user, access) = state.org(headers, org).await?;
    if can_manage(&user, &access) {
        return Ok((user, access));
    }
    let named = match group_of(slot) {
        Some(group) => groups_of(&load(&state.records.db, org).await?, &user.email)
            .iter()
            .any(|g| g == group),
        None => false,
    };
    if named {
        return Ok((user, access));
    }
    Err(ApiError::forbidden(
        "Only the organization's owners and admins, or the people they named for this kind of connection, can change it.",
    ))
}

fn hold(org: &str, email: &str) -> String {
    format!("{org}|{}", email.to_lowercase())
}

fn place(key: &str) -> String {
    format!("step-up|{key}")
}

fn masked(email: &str) -> String {
    match email.split_once('@') {
        Some((name, host)) => format!("{}•••@{host}", name.chars().take(1).collect::<String>()),
        None => email.to_owned(),
    }
}

fn needed(why: &str) -> ApiError {
    ApiError {
        extra: Some(("stepUp", json!(true))),
        ..ApiError::forbidden(why)
    }
}

/// Asks for a code when the organization wants one before keys change; checks and uses it up. Without the rule it
/// lets everything through.
pub async fn require_code(
    ext: &Integrations,
    state: &AppState,
    org: &str,
    user: &User,
    code: &str,
) -> ApiResult<()> {
    let db = &state.records.db;
    if !load(db, org).await?.step_up {
        return Ok(());
    }
    check_code(ext, db, org, &user.email, code).await
}

async fn check_code(
    ext: &Integrations,
    db: &Database,
    org: &str,
    email: &str,
    code: &str,
) -> ApiResult<()> {
    let key = hold(org, email);
    let coll: Collection<Document> = db.collection(CODES);
    let again = "Ask for a code: it is sent to your email address.";
    if code.trim().is_empty() {
        return Err(needed(again));
    }
    let Some(row) = coll.find_one(doc! { "_id": &key }).await? else {
        return Err(needed(again));
    };
    let hash = crate::store::sealed_bytes(&row, "hash").unwrap_or_default();
    let tries = row.get_i64("tries").unwrap_or(0);
    // A try is counted before the code is compared.
    let counted = coll
        .find_one_and_update(
            doc! { "_id": &key, "tries": { "$lt": TRIES } },
            doc! { "$inc": { "tries": 1_i64 } },
        )
        .await?;
    if counted.is_none() || tries >= TRIES {
        coll.delete_one(doc! { "_id": &key }).await?;
        return Err(needed("Too many wrong codes. Ask for a new one."));
    }
    if !ext
        .vault
        .mac_is(&place(&key), code.trim().as_bytes(), &hash)
    {
        return Err(needed("That code is not right."));
    }
    coll.delete_one(doc! { "_id": &key }).await?;
    Ok(())
}

/// Sends a new code to the person's own address. `Some(masked address)` when it went out.
pub async fn issue(
    ext: &Integrations,
    records: &Records,
    org: &str,
    email: &str,
) -> Result<String, String> {
    let key = hold(org, email);
    let coll: Collection<Document> = records.db.collection(CODES);
    let wait = coll
        .find_one(doc! { "_id": &key })
        .await
        .map_err(|e| e.to_string())?
        .and_then(|d| d.get_datetime("sentAt").ok().map(|t| t.timestamp_millis()));
    if wait.is_some_and(|at| DateTime::now().timestamp_millis() - at < WAIT_MS) {
        return Err("A code was sent a moment ago. Wait half a minute for it.".into());
    }
    let connection = dispatch::pick(records, org, "integrations", "Integrations", "email")
        .await
        .map_err(|_| "Connect an email provider first: the code is sent by email.".to_owned())?;
    let name = tenancy::org_name(&records.db, org)
        .await
        .map_err(|e| e.to_string())?;
    let code = crate::codes::digits(6);
    let hash = ext.vault.mac(&place(&key), code.as_bytes());
    let message = Outbound::Message {
        to: email.to_owned(),
        subject: format!("Your code for {name}"),
        body: format!(
            "<h2>{org}</h2><p>Your code to change or download connection keys is:</p>\
             <p style=\"font-size:28px;font-weight:700;letter-spacing:6px\">{code}</p>\
             <p>It works for {MINUTES} minutes and once. If you did not ask for it, someone with your sign-in may be trying \
             to change your connections: tell an owner.</p>",
            org = escape(&name)
        ),
        params: vec![],
        template: None,
        options: Box::new(Options::default()),
    };
    let sent = sends::send_with(
        ext,
        records,
        &connection,
        &message,
        &uuid::Uuid::new_v4().simple().to_string(),
    )
    .await?;
    sent.result
        .map_err(|e| format!("The email did not go: {e}"))?;
    coll.replace_one(
        doc! { "_id": &key },
        doc! { "_id": &key, "hash": crate::store::binary(hash), "tries": 0_i64, "sentAt": DateTime::now(),
            "expireAt": expiry(Duration::from_secs(MINUTES * 60)) },
    )
    .upsert(true)
    .await
    .map_err(|e| e.to_string())?;
    Ok(masked(email))
}

async fn show(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    let all = load(&state.records.db, &org).await?;
    let slots = slots_of(&state, &org, &user, &access).await?;
    let mut out = json!({ "canManage": can_manage(&user, &access), "stepUp": all.step_up,
        "manages": slots, "groups": groups_of(&all, &user.email) });
    if can_manage(&user, &access) {
        let members = tenancy::members(&state.records.db, &org)
            .await
            .map_err(|e| ApiError::internal(&e))?;
        out["delegates"] = json!(all.delegates);
        out["members"] = json!(
            members
                .iter()
                .filter(|m| m.role == "member")
                .map(|m| json!({ "email": m.email }))
                .collect::<Vec<_>>()
        );
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
struct Emails {
    emails: Vec<String>,
}

/// Names the members who manage one group of connections (an empty list takes them away).
pub async fn set_delegates(
    state: &AppState,
    org: &str,
    group: &str,
    emails: &[String],
    by: &str,
) -> ApiResult<Vec<String>> {
    if !providers::registry().groups.iter().any(|g| g.id == group) {
        return Err(ApiError::bad_request("Unknown group of connections."));
    }
    let mut chosen: Vec<String> = Vec::new();
    for e in emails {
        let e = e.trim().to_lowercase();
        if !e.is_empty() && !chosen.contains(&e) {
            chosen.push(e);
        }
    }
    if chosen.len() > MOST {
        return Err(ApiError::bad_request(format!(
            "Name at most {MOST} people for one group."
        )));
    }
    let members = tenancy::members(&state.records.db, org)
        .await
        .map_err(|e| ApiError::internal(&e))?;
    for e in &chosen {
        match members.iter().find(|m| m.email.eq_ignore_ascii_case(e)) {
            None => {
                return Err(ApiError::bad_request(format!(
                    "{e} is not a member of this organization."
                )));
            }
            Some(m) if m.role != "member" => {
                return Err(ApiError::bad_request(format!(
                    "{e} is an owner or admin and manages every connection already."
                )));
            }
            Some(_) => {}
        }
    }
    rules(&state.records.db)
        .update_one(
            doc! { "_id": org },
            doc! { "$set": { format!("delegates.{group}"): &chosen, "updatedAt": DateTime::now(), "by": by } },
        )
        .upsert(true)
        .await?;
    Ok(chosen)
}

async fn only_managers(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
) -> ApiResult<(User, OrgAccess)> {
    crate::routes::manager(state, headers, org).await
}

async fn delegate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, group)): Path<(String, String)>,
    Json(b): Json<Emails>,
) -> ApiResult<Json<Value>> {
    let (user, _) = only_managers(&state, &headers, &org).await?;
    let emails = set_delegates(&state, &org, &group, &b.emails, &user.email).await?;
    Ok(Json(json!({ "group": group, "emails": emails })))
}

#[derive(Deserialize)]
struct StepUp {
    on: bool,
    #[serde(default)]
    code: String,
}

async fn step_up(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<StepUp>,
) -> ApiResult<Json<Value>> {
    let (user, _) = only_managers(&state, &headers, &org).await?;
    let db = &state.records.db;
    // Either way the person proves that the code reaches them: a rule nobody can meet would lock everybody out.
    check_code(&ext, db, &org, &user.email, &b.code).await?;
    rules(db)
        .update_one(
            doc! { "_id": &org },
            doc! { "$set": { "stepUp": b.on, "updatedAt": DateTime::now(), "by": &user.email } },
        )
        .upsert(true)
        .await?;
    Ok(Json(json!({ "stepUp": b.on })))
}

async fn send_code(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    let named = !groups_of(&load(&state.records.db, &org).await?, &user.email).is_empty();
    if !can_manage(&user, &access) && !named {
        return Err(ApiError::forbidden("You do not manage any connection."));
    }
    let to = issue(&ext, &state.records, &org, &user.email)
        .await
        .map_err(ApiError::bad_request)?;
    Ok(Json(json!({ "sentTo": to, "minutes": MINUTES })))
}

#[derive(Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, portal_engine::mcp::schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(deny_unknown_fields)]
struct Group {
    /// The group of the Connections page: communications, storage, domains, analytics ... from `list_connection_managers`.
    group: String,
    /// The members who may change connections of this group; empty takes everybody away. Owners and admins always may.
    emails: Vec<String>,
}

pub fn tools() -> Vec<portal_engine::mcp::McpTool> {
    use portal_engine::mcp::{McpTool, ToolCall};
    vec![
        McpTool::read(
            "list_connection_managers",
            "Which members were named to manage one group of connections (owners and admins manage all), and whether \
             changing or downloading keys asks for an emailed code.",
            |call: ToolCall, _: NoArgs| async move {
                let all = load(&call.state.records.db, &call.org).await?;
                let groups: Vec<Value> = providers::registry()
                    .groups
                    .iter()
                    .map(|g| json!({ "group": g.id, "name": g.name, "managers": all.delegates.get(&g.id) }))
                    .collect();
                Ok(json!({ "groups": groups, "askForCode": all.step_up }))
            },
        ),
        McpTool::write(
            "set_connection_managers",
            "Name the members who may change the connections of one group (Communications, Storage, Domain control ...). \
             They cannot reach other groups, and a group's managers are replaced by this list.",
            |call: ToolCall, a: Group| async move {
                let emails = set_delegates(
                    &call.state,
                    &call.org,
                    a.group.trim(),
                    &a.emails,
                    &call.actor.email,
                )
                .await?;
                Ok(json!({ "group": a.group.trim(), "managers": emails }))
            },
        )
        .confirmed(),
    ]
}
