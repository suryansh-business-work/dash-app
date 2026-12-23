//! The Integrations API (under /api, behind the engine's write guard).

use crate::Integrations;
use crate::adapters::{self, Options, Outbound};
use crate::dispatch;
use crate::inbound;
use crate::mailbox_work;
use crate::oauth;
use crate::providers::{self, AuthKind, Category, SOURCE};
use crate::store::{self, Conn, Status};
use crate::{ai_catalogue, health, receipts, requests, sends, templates, transfer};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{self, Bson, Document, doc};
use portal_engine::auth::User;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::tenancy::OrgAccess;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;

pub type Ext = Extension<Arc<Integrations>>;
/// The organization and the connection of an address.
pub type One = Path<(String, String)>;

/// Every connection test, passed or failed, with how long it took.
pub const TESTS: &str = "tests";

pub fn router(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/integrations/providers", get(provider_list))
        .route("/o/{org}/connections", get(list).post(create))
        .route("/o/{org}/connections/export", post(transfer::export))
        .route("/o/{org}/connections/import", post(transfer::import))
        .route("/o/{org}/connections/{id}", put(update).delete(remove))
        .route("/o/{org}/connections/{id}/default", put(set_default))
        .route("/o/{org}/connections/{id}/active", put(set_active))
        .route("/o/{org}/connections/{id}/test", post(test))
        .route("/o/{org}/connections/{id}/send", post(send_test))
        .route("/o/{org}/connections/{id}/upload", post(upload))
        .route("/o/{org}/connections/{id}/authorize", post(authorize))
        .route("/o/{org}/tests", get(tests))
        .route("/o/{org}/requests", post(requests::create))
        .route("/o/{org}/maps", get(maps))
        .route("/oauth/callback", get(callback))
        .route("/voice/answer", get(voice_answer))
        .layer(Extension(ext))
}

fn redirect_uri(state: &AppState) -> String {
    oauth::redirect_uri(&state.cfg.public_origin)
}

pub fn can_manage(user: &User, access: &OrgAccess) -> bool {
    user.admin || matches!(access.role.as_str(), "owner" | "admin")
}

pub async fn manager(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
) -> ApiResult<(User, OrgAccess)> {
    let (user, access) = state.org(headers, org).await?;
    if !can_manage(&user, &access) {
        return Err(ApiError::forbidden(
            "Only the organization's owners and admins can change integrations.",
        ));
    }
    Ok((user, access))
}

/// Who may change one connection: owners and admins, or a member named for its group (`access.rs`). Its record comes
/// with the answer, so a missing one is a 404 only for somebody who may change connections of its slot.
pub async fn manager_of(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    id: &str,
) -> ApiResult<(User, Document)> {
    let found = store::coll(&state.records.db)
        .find_one(doc! { "_id": id, "org": org })
        .await?;
    let slot = found.as_ref().map(slot_of).unwrap_or_default();
    let (user, _) = crate::access::manager_of(state, headers, org, &slot).await?;
    let d = found.ok_or_else(|| ApiError::not_found("No such connection."))?;
    Ok((user, d))
}

pub fn invalid(fields: Map<String, Value>) -> ApiError {
    ApiError {
        status: StatusCode::UNPROCESSABLE_ENTITY,
        message: "Check the highlighted fields.".into(),
        extra: Some(("fields", Value::Object(fields))),
    }
}

/// A default chosen by two people at the same moment: the database kept one.
fn default_error(e: &mongodb::error::Error) -> ApiError {
    if store::duplicate(e) || e.contains_label("TransientTransactionError") {
        ApiError {
            status: StatusCode::CONFLICT,
            message: "Someone else changed the default at the same moment. Reload and try again."
                .into(),
            extra: None,
        }
    } else {
        ApiError::internal(e)
    }
}

pub async fn find(state: &AppState, org: &str, id: &str) -> ApiResult<Document> {
    store::coll(&state.records.db)
        .find_one(doc! { "_id": id, "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found("No such connection."))
}

/// The same, with its settings and keys.
pub async fn opened(
    ext: &Integrations,
    state: &AppState,
    org: &str,
    id: &str,
) -> ApiResult<(Document, Conn)> {
    let d = find(state, org, id).await?;
    let conn = store::open(&ext.vault, &d).map_err(ApiError::bad_request)?;
    Ok((d, conn))
}

pub fn slot_of(d: &Document) -> String {
    d.get_str("slot").map_or_else(
        |_| {
            providers::provider(d.get_str("provider").unwrap_or_default())
                .map_or_else(String::new, |p| p.slot().to_owned())
        },
        str::to_owned,
    )
}

/// What a connection to this provider can do besides sending, so the page offers only that.
fn can(id: &str) -> Vec<&'static str> {
    let whatsapp = providers::provider(id).is_some_and(|p| p.category == Category::Whatsapp);
    [
        ("messages", whatsapp),
        (
            "reports",
            crate::receipts::supported(id) || crate::gateway::of(id).is_some(),
        ),
        ("templates", whatsapp),
        ("balance", crate::carrier::has_balance(id)),
        ("records", crate::carrier::has_records(id)),
        ("code", id == "msg91-otp"),
        ("slack", id == "slack"),
        ("number", crate::whatsapp::has_number(id)),
        ("costs", whatsapp),
        ("status", crate::reconcile::supported(id)),
        (
            "models",
            providers::provider(id).is_some_and(|p| p.category == Category::Ai),
        ),
        ("mail", crate::mailbox::supported(id)),
        ("social", crate::social_read::supported(id)),
        ("hooks", crate::social_sync::posts(id)),
        (
            "rates",
            providers::provider(id).is_some_and(|p| p.category == Category::Shipping),
        ),
    ]
    .into_iter()
    .filter_map(|(what, yes)| yes.then_some(what))
    .collect()
}

async fn provider_list(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    state.user(&headers)?;
    let mut reg: Value = serde_json::from_str(SOURCE).map_err(|e| ApiError::internal(&e))?;
    reg["redirectUri"] = json!(redirect_uri(&state));
    for p in reg["providers"].as_array_mut().into_iter().flatten() {
        let id = p["id"].as_str().unwrap_or_default();
        p["can"] = json!(can(id));
    }
    Ok(Json(reg).into_response())
}

/// Every connection of the organization, oldest first.
pub async fn views(state: &AppState, ext: &Integrations, org: &str) -> ApiResult<Vec<Value>> {
    let docs: Vec<Document> = store::coll(&state.records.db)
        .find(doc! { "org": org })
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?;
    Ok(docs.iter().map(|d| store::view(&ext.vault, d)).collect())
}

async fn list(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (user, access) = state.org(&headers, &org).await?;
    let manages = crate::access::slots_of(&state, &org, &user, &access).await?;
    Ok(Json(
        json!({ "connections": views(&state, &ext, &org).await?, "canManage": can_manage(&user, &access),
            "manages": manages }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Body {
    #[serde(default)]
    provider: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    values: Map<String, Value>,
    #[serde(default)]
    portals: Vec<String>,
    /// What it is for, for the people who manage it.
    #[serde(default)]
    notes: String,
    /// Make it the default of its slot (an edit never takes the default away: choose another instead).
    #[serde(default)]
    is_default: bool,
    /// New connections only: start switched off.
    #[serde(default)]
    active: Option<bool>,
    #[serde(default)]
    version: i64,
    /// The code sent by email, when the organization asks for one before keys change (`access.rs`).
    #[serde(default)]
    code: String,
}

pub fn check_name(name: &str, portals: &[String], notes: &str) -> Result<(), Map<String, Value>> {
    let mut e = Map::new();
    if notes.chars().count() > 1000 {
        e.insert(
            "notes".into(),
            json!("Keep the notes under 1,000 characters."),
        );
    }
    if name.trim().is_empty() || name.len() > 80 {
        e.insert(
            "name".into(),
            json!("Give the connection a name (up to 80 characters)."),
        );
    }
    let ids = portal_engine::catalog::catalog().ids();
    if portals.iter().any(|p| !ids.contains(p)) {
        e.insert("portals".into(), json!("Unknown portal."));
    }
    if e.is_empty() { Ok(()) } else { Err(e) }
}

/// After a connection is added: it becomes the slot's default when asked, or when the slot has none.
pub async fn settle_default(
    state: &AppState,
    org: &str,
    slot: &str,
    id: &str,
    make: bool,
) -> ApiResult<()> {
    let db = &state.records.db;
    if make {
        store::make_default(db, org, slot, id)
            .await
            .map_err(|e| default_error(&e))
    } else {
        store::fill_default(db, org, slot)
            .await
            .map_err(|e| ApiError::internal(&e))
    }
}

async fn create(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Body>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let provider = providers::provider(&body.provider);
    let slot = provider.map(|p| p.slot()).unwrap_or_default();
    let (user, _) = crate::access::manager_of(&state, &headers, &org, slot).await?;
    let provider = provider.ok_or_else(|| ApiError::bad_request("Unknown provider."))?;
    let mut errors = check_name(&body.name, &body.portals, &body.notes)
        .err()
        .unwrap_or_default();
    let split = store::split(provider, &body.values, None);
    if let Err(e) = &split {
        errors.extend(e.clone());
    }
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    let (config, secrets) = split.expect("checked");
    let draft = store::Draft {
        org: &org,
        provider,
        name: body.name.trim(),
        config: &config,
        portals: &body.portals,
        notes: body.notes.trim(),
        active: body.active.unwrap_or(true),
        by: &user.email,
    };
    let d = store::draft_doc(&ext.vault, &draft, &secrets).map_err(|e| ApiError::internal(&e))?;
    let id = d.get_str("_id").unwrap_or_default().to_owned();
    store::coll(&state.records.db).insert_one(&d).await?;
    settle_default(&state, &org, provider.slot(), &id, body.is_default).await?;
    let saved = find(&state, &org, &id).await?;
    inbound::tell_number(&ext, &state.records, &saved, "created").await;
    Ok((StatusCode::CREATED, Json(store::view(&ext.vault, &saved))))
}

async fn update(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<Body>,
) -> ApiResult<Json<Value>> {
    let (user, current) = manager_of(&state, &headers, &org, &id).await?;
    if current.get_i64("version").unwrap_or(1) != body.version {
        return Err(ApiError::conflict(store::view(&ext.vault, &current)));
    }
    let previous = store::open(&ext.vault, &current).map_err(ApiError::bad_request)?;
    let mut errors = check_name(&body.name, &body.portals, &body.notes)
        .err()
        .unwrap_or_default();
    let split = store::split(previous.provider, &body.values, Some(&previous));
    if let Err(e) = &split {
        errors.extend(e.clone());
    }
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    let (config, secrets) = split.expect("checked");
    let new_keys = previous.provider.fields.iter().any(|f| {
        f.secret
            && body
                .values
                .get(&f.key)
                .is_some_and(|v| !oauth::value_str(v).trim().is_empty())
    });
    if new_keys {
        crate::access::require_code(&ext, &state, &org, &user, &body.code).await?;
    }
    // New app credentials invalidate the old authorization.
    let reauth = previous.provider.auth == AuthKind::Oauth
        && (config.get("client_id") != previous.config.get("client_id")
            || secrets.get("client_secret") != previous.secrets.get("client_secret")
            || config.get("tenant") != previous.config.get("tenant"));
    let mut secrets = secrets;
    let mut set = doc! { "name": body.name.trim(), "config": bson::to_document(&config).unwrap_or_default(), "portals": &body.portals, "notes": body.notes.trim(), "updatedAt": store::now() };
    if reauth {
        for k in ["access_token", "refresh_token", "expires_at", "page_token"] {
            secrets.remove(k);
        }
        set.insert("status", Status::NeedsAuthorization.as_str());
        set.insert(
            "statusMessage",
            "The app credentials changed: press Authorize again.",
        );
        set.insert("account", doc! {});
        set.insert("tokenExpiresAt", Bson::Null);
    }
    let sealed = ext
        .vault
        .seal(&secrets, &Conn::aad(&org, &id, &previous.provider.id))
        .map_err(|e| ApiError::internal(&e))?;
    set.insert("secret", store::binary(sealed));
    let mut change = doc! { "$set": set, "$inc": { "version": 1 } };
    if config.get("read_mail").is_none_or(|v| v != "yes") {
        // Switched on again, only what comes from then on is told.
        change.insert("$unset", doc! { "mail": "" });
    }
    let res = store::coll(&state.records.db)
        .find_one_and_update(
            doc! { "_id": &id, "org": &org, "version": body.version },
            change,
        )
        .return_document(mongodb::options::ReturnDocument::After)
        .await?;
    let updated = res.ok_or_else(|| ApiError::conflict(store::view(&ext.vault, &current)))?;
    inbound::tell_number(&ext, &state.records, &updated, "updated").await;
    if body.is_default && !updated.get_bool("isDefault").unwrap_or(false) {
        settle_default(&state, &org, &slot_of(&updated), &id, true).await?;
        return Ok(Json(store::view(
            &ext.vault,
            &find(&state, &org, &id).await?,
        )));
    }
    Ok(Json(store::view(&ext.vault, &updated)))
}

async fn remove(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let (_, d) = manager_of(&state, &headers, &org, &id).await?;
    store::coll(&state.records.db)
        .delete_one(doc! { "_id": &id, "org": &org })
        .await?;
    inbound::tell_number(&ext, &state.records, &d, "deleted").await;
    templates::forget(&state.records, &org, &id).await?;
    ai_catalogue::forget(&state.records, &org, &id).await?;
    if d.get_bool("isDefault").unwrap_or(false) {
        // The slot's oldest active connection takes over, so the slot keeps working.
        settle_default(&state, &org, &slot_of(&d), &id, false).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Makes a connection the default of its slot (and switches it on): every other in the slot stops being default.
pub async fn choose_default(state: &AppState, org: &str, id: &str) -> ApiResult<()> {
    let d = find(state, org, id).await?;
    settle_default(state, org, &slot_of(&d), id, true).await
}

async fn set_default(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    manager_of(&state, &headers, &org, &id).await?;
    choose_default(&state, &org, &id).await?;
    Ok(Json(
        json!({ "connections": views(&state, &ext, &org).await?, "canManage": true }),
    ))
}

#[derive(Deserialize)]
struct ActiveBody {
    active: bool,
}

/// Switches a connection on or off. Switched off, nothing sends through it, even as the default; switched on in a
/// slot without a default, it becomes the default.
pub async fn activate(
    state: &AppState,
    ext: &Integrations,
    org: &str,
    id: &str,
    active: bool,
) -> ApiResult<()> {
    let d = find(state, org, id).await?;
    store::coll(&state.records.db)
        .update_one(
            doc! { "_id": id, "org": org },
            doc! { "$set": { "active": active, "updatedAt": store::now() } },
        )
        .await?;
    if active {
        settle_default(state, org, &slot_of(&d), id, false).await?;
    }
    let after = find(state, org, id).await?;
    inbound::tell_number(ext, &state.records, &after, "updated").await;
    Ok(())
}

async fn set_active(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<ActiveBody>,
) -> ApiResult<Json<Value>> {
    manager_of(&state, &headers, &org, &id).await?;
    activate(&state, &ext, &org, &id, body.active).await?;
    Ok(Json(
        json!({ "connections": views(&state, &ext, &org).await?, "canManage": true }),
    ))
}

async fn test(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (user, d) = manager_of(&state, &headers, &org, &id).await?;
    health::testing(&state, &headers, &org, health::TESTING)?;
    let t = health::test(&ext, &state.records, &d, &user.email).await?;
    Ok(Json(
        json!({ "ok": t.result.is_ok(), "message": t.result.unwrap_or_else(|e| e), "durationMs": t.millis, "connection": store::view(&ext.vault, &t.after) }),
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TestsQuery {
    connection: String,
    limit: i64,
}

/// The Test log, newest first: of one connection (`?connection=`), or the organization's (for a download).
async fn tests(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<TestsQuery>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    let mut filter = doc! { "orgId": &org, "deletedAt": Bson::Null };
    if !q.connection.is_empty() {
        filter.insert("values.connectionId", &q.connection);
    }
    let limit = if q.limit <= 0 { 50 } else { q.limit.min(5000) };
    let docs: Vec<Document> = state
        .records
        .coll(TESTS)
        .find(filter)
        .sort(doc! { "createdAt": -1, "_id": -1 })
        .limit(limit)
        .await?
        .try_collect()
        .await?;
    Ok(Json(json!({
        "tests": docs.iter().map(|d| RecordView::from_doc(d).json()).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct SendBody {
    pub to: String,
    pub subject: String,
    pub body: String,
    pub template: String,
    pub agent: String,
    pub title: String,
    pub media_url: String,
    /// WhatsApp: the language of the template.
    pub language: String,
    pub link: String,
}

/// What a test send from the connection card does: `(channel, outbound, recipient)`.
pub fn test_outbound(
    provider: &providers::Provider,
    b: &SendBody,
) -> ApiResult<(&'static str, Outbound, String)> {
    let opt = |s: &str| Some(s.trim().to_owned()).filter(|v| !v.is_empty());
    let message = |to: &str, subject: &str, body: &str, template: Option<String>| {
        let params = if template.is_some() {
            body.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect()
        } else {
            vec![]
        };
        Outbound::Message {
            to: to.to_owned(),
            subject: subject.to_owned(),
            body: body.to_owned(),
            template,
            params,
            options: Box::new(if provider.category == Category::Whatsapp {
                Options {
                    language: b.language.trim().to_owned(),
                    media_url: opt(&b.media_url),
                    ..Options::default()
                }
            } else {
                Options {
                    link: opt(&b.link).unwrap_or_default(),
                    ..Options::default()
                }
            }),
        }
    };
    let planned = match provider.category {
        Category::Email | Category::Sms | Category::Whatsapp => {
            let ch = match provider.category {
                Category::Email => "email",
                Category::Sms if provider.slot() == "otp" => "otp",
                Category::Sms => "sms",
                _ => "whatsapp",
            };
            (
                ch,
                message(&b.to, &b.subject, &b.body, opt(&b.template)),
                b.to.clone(),
            )
        }
        Category::Voice => (
            "call",
            Outbound::Call {
                to: b.to.clone(),
                agent: b.agent.clone(),
            },
            b.to.clone(),
        ),
        Category::Social => (
            "post",
            Outbound::Post {
                text: b.body.clone(),
                title: b.title.clone(),
                media_url: opt(&b.media_url),
                link: opt(&b.link),
                extra: Box::default(),
            },
            provider.name.clone(),
        ),
        Category::Push => (
            "push",
            message(&b.to, &b.title, &b.body, None),
            crate::webhooks::masked(&b.to),
        ),
        Category::Chat => (
            "slack",
            message(&b.to, &b.title, &b.body, None),
            b.to.clone(),
        ),
        Category::Ai => {
            if b.body.trim().is_empty() {
                return Err(ApiError::bad_request("Write a prompt to send."));
            }
            (
                "ai",
                Outbound::Prompt {
                    prompt: b.body.trim().to_owned(),
                },
                provider.name.clone(),
            )
        }
        Category::Storage => {
            return Err(ApiError::bad_request(
                "Storage connections take a file: use Upload.",
            ));
        }
        Category::Maps
        | Category::Store
        | Category::Code
        | Category::Domains
        | Category::Analytics
        | Category::Data
        | Category::Search
        | Category::Verify
        | Category::Shipping
        | Category::Login
        | Category::Speech
        | Category::Stock
        | Category::Kyc
        | Category::Payments => {
            return Err(ApiError::bad_request(
                "This connection does not send anything: use Test.",
            ));
        }
    };
    let (channel, _, recipient) = &planned;
    // Team chat may go to the connection's default channel.
    if (recipient.trim().is_empty() && *channel != "slack")
        || (*channel == "call" && b.agent.trim().is_empty())
    {
        return Err(ApiError::bad_request(if *channel == "call" {
            "Enter both phone numbers."
        } else {
            "Enter who to send it to."
        }));
    }
    Ok(planned)
}

/// Writes a delivery for something sent from this portal (a test send, an upload).
async fn log_delivery(
    records: &Records,
    org: &str,
    by: &str,
    mut delivery: Map<String, Value>,
    result: &Result<adapters::Sent, String>,
) -> ApiResult<()> {
    delivery.insert("requestedBy".into(), json!("Integrations"));
    match result {
        Ok(sent) => {
            delivery.insert("status".into(), json!(sent.status));
            delivery.insert("reference".into(), json!(sent.reference));
            delivery.insert("sentAt".into(), json!(dispatch::now_iso()));
            if let Some(l) = &sent.link {
                delivery.insert("link".into(), json!(l));
            }
            if let Some(a) = &sent.detail {
                delivery.insert("answer".into(), json!(crate::http::truncate(a, 4000)));
            }
        }
        Err(e) => {
            delivery.insert("status".into(), json!("failed"));
            delivery.insert("error".into(), json!(crate::http::truncate(e, 400)));
        }
    }
    records
        .create(org, dispatch::MODULE, &delivery, None, &Actor::person(by))
        .await?;
    Ok(())
}

/// "Send a test" from the connection card; logged as a delivery like any other.
async fn send_test(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<SendBody>,
) -> ApiResult<Json<Value>> {
    let (user, d) = manager_of(&state, &headers, &org, &id).await?;
    health::testing(&state, &headers, &org, health::SENDING)?;
    let provider = providers::provider(d.get_str("provider").unwrap_or_default())
        .ok_or_else(|| ApiError::bad_request("Unknown provider."))?;
    let (channel, out, recipient) = test_outbound(provider, &b)?;
    let key = uuid::Uuid::new_v4().simple().to_string();
    let result = sends::send_with(&ext, &state.records, &d, &out, &key)
        .await
        .and_then(|w| w.result);
    let mut delivery = Map::new();
    let summary = match &out {
        Outbound::Prompt { prompt } => crate::http::truncate(prompt, 80),
        _ => format!("Test from {}", user.email),
    };
    delivery.insert("summary".into(), json!(summary));
    delivery.insert("channel".into(), json!(channel));
    delivery.insert("recipient".into(), json!(recipient));
    delivery.insert("provider".into(), json!(provider.name));
    delivery.insert(
        "connection".into(),
        json!(d.get_str("name").unwrap_or_default()),
    );
    delivery.insert("connectionId".into(), json!(id));
    log_delivery(&state.records, &org, &user.email, delivery, &result).await?;
    if let Ok(sent) = &result
        && let Ok(conn) = store::open(&ext.vault, &d)
    {
        receipts::settle_for(&state.records, &conn, &sent.reference).await;
    }
    Ok(Json(match result {
        Ok(sent) => {
            json!({ "ok": true, "message": format!("Sent ({}).", sent.status), "reference": sent.reference, "link": sent.link, "answer": sent.detail })
        }
        Err(e) => json!({ "ok": false, "message": e }),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadBody {
    /// A file uploaded to this portal first (`POST /api/o/:org/files`), which checks its size and type.
    file_id: String,
    /// The folder in the storage, optional.
    #[serde(default)]
    folder: String,
}

/// Uploads a file through a storage connection and logs it as a delivery.
async fn upload(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(b): Json<UploadBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = manager_of(&state, &headers, &org, &id).await?;
    let by = &user.email;
    store_file(&ext, &state.records, &org, by, &id, &b.file_id, &b.folder)
        .await
        .map(Json)
}

/// Puts a file of the portal into a storage connection, and says where it is.
pub async fn store_file(
    ext: &Integrations,
    records: &Records,
    org: &str,
    by: &str,
    id: &str,
    file: &str,
    folder: &str,
) -> ApiResult<Value> {
    let d = store::coll(&records.db)
        .find_one(doc! { "_id": id, "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found("No such connection."))?;
    let mut conn = store::open(&ext.vault, &d).map_err(ApiError::bad_request)?;
    if conn.provider.category != Category::Storage {
        return Err(ApiError::bad_request(
            "Only storage connections take uploads.",
        ));
    }
    let db = &records.db;
    let meta = portal_engine::files::lookup(db, org, &[file.to_owned()])
        .await?
        .remove(file)
        .ok_or_else(|| ApiError::not_found("Upload the file first."))?;
    let mut stream = portal_engine::files::bucket(db)
        .open_download_stream(Bson::String(meta.id.clone()))
        .await?;
    let mut bytes = Vec::new();
    futures::AsyncReadExt::read_to_end(&mut stream, &mut bytes)
        .await
        .map_err(|e| ApiError::internal(&e))?;
    let folder = folder.trim().trim_matches('/');
    let path = if folder.is_empty() {
        meta.name.clone()
    } else {
        format!("{folder}/{}", meta.name)
    };
    let before = conn.secrets.clone();
    let result = crate::storage::upload(&ext.ctx, &mut conn, &path, &meta.mime, bytes).await;
    if conn.secrets != before {
        store::save_secrets(db, &ext.vault, &conn).await?;
    }
    let mut delivery = Map::new();
    delivery.insert("summary".into(), json!(format!("Upload {}", meta.name)));
    delivery.insert("channel".into(), json!("upload"));
    delivery.insert("recipient".into(), json!(path));
    delivery.insert("provider".into(), json!(conn.provider.name));
    delivery.insert("connection".into(), json!(conn.name));
    let sent = result.map(|u| adapters::Sent {
        link: Some(u.url.clone()),
        ..adapters::Sent::new(u.path, "uploaded")
    });
    log_delivery(records, org, by, delivery, &sent).await?;
    Ok(match sent {
        Ok(s) => {
            json!({ "ok": true, "message": "Uploaded.", "url": s.link, "path": s.reference })
        }
        Err(e) => json!({ "ok": false, "message": e }),
    })
}

/// Starts OAuth: remembers a hashed state (and the PKCE verifier, sealed) and returns the consent URL.
async fn authorize(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (user, _) = manager_of(&state, &headers, &org, &id).await?;
    let (_, conn) = opened(&ext, &state, &org, &id).await?;
    let start = oauth::Start {
        by: &user.email,
        redirect: &redirect_uri(&state),
        from: "",
        warmup: false,
    };
    let url = oauth::begin(&ext.vault, &state.records.db, &conn, &start)
        .await
        .map_err(ApiError::bad_request)?;
    Ok(Json(json!({ "url": url })))
}

/// Where a sign-in ends: here, or in Communications when a person began it there.
fn home(state: &AppState, pending: &Document) -> (String, &'static str) {
    if pending.get_str("from") == Ok(mailbox_work::FROM) {
        let there = portal_engine::config::portal_url(mailbox_work::FROM);
        return (there, mailbox_work::PAGE);
    }
    (state.cfg.public_origin.clone(), "connections")
}

fn back((origin, page): &(String, &'static str), org: &str, query: &[(&str, &str)]) -> Response {
    let q = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(query)
        .finish();
    let origin = origin.trim_end_matches('/');
    Redirect::to(&format!("{origin}/o/{org}/{page}?{q}")).into_response()
}

/// The provider sends the browser back here.
async fn callback(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(st) = q.get("state") else {
        return (StatusCode::BAD_REQUEST, "Missing state.").into_response();
    };
    let hash = hex::encode(Sha256::digest(st.as_bytes()));
    let Ok(Some(d)) = store::coll(&state.records.db)
        .find_one(doc! { "oauth.state": &hash })
        .await
    else {
        return (
            StatusCode::BAD_REQUEST,
            "This authorization link has expired. Start again from Integrations.",
        )
            .into_response();
    };
    let org = d.get_str("org").unwrap_or_default().to_owned();
    let id = d.get_str("_id").unwrap_or_default().to_owned();
    let pending = d.get_document("oauth").cloned().unwrap_or_default();
    let home = home(&state, &pending);
    let _ = store::coll(&state.records.db)
        .update_one(doc! { "_id": &id }, doc! { "$unset": { "oauth": "" } })
        .await;
    let fresh = pending.get_datetime("at").is_ok_and(|t| {
        mongodb::bson::DateTime::now().timestamp_millis() - t.timestamp_millis() < 15 * 60 * 1000
    });
    let same_person = state
        .user(&headers)
        .is_ok_and(|u| Some(u.email.as_str()) == pending.get_str("by").ok());
    if !fresh || !same_person {
        return back(
            &home,
            &org,
            &[(
                "error",
                "The authorization expired or was started by someone else. Try again.",
            )],
        );
    }
    if let Some(e) = q.get("error") {
        let why = q
            .get("error_description")
            .map_or(e.as_str(), String::as_str);
        return back(
            &home,
            &org,
            &[("error", &format!("The provider said: {why}"))],
        );
    }
    let Some(code) = q.get("code") else {
        return back(&home, &org, &[("error", "The provider sent no code.")]);
    };
    let verifier = store::sealed_bytes(&pending, "verifier")
        .and_then(|b| ext.vault.open(&b, &format!("oauth|{id}")).ok())
        .and_then(|m| m.get("verifier").and_then(Value::as_str).map(str::to_owned));
    let mut conn = match store::open(&ext.vault, &d) {
        Ok(c) => c,
        Err(e) => return back(&home, &org, &[("error", &e)]),
    };
    let result = oauth::complete(&ext.ctx, &mut conn, code, &redirect_uri(&state), verifier).await;
    match result {
        Ok(()) => {
            if pending.get_str("from") == Ok(mailbox_work::FROM)
                && let Some(e) = mailbox_work::twin(&state.records.db, &conn).await
            {
                return back(&home, &org, &[("error", &e)]);
            }
            if let Err(e) = store::save_secrets(&state.records.db, &ext.vault, &conn).await {
                return back(&home, &org, &[("error", &e.to_string())]);
            }
            let _ = store::coll(&state.records.db)
                .update_one(
                    doc! { "_id": &id },
                    mailbox_work::signed_in(&d, &conn, &pending),
                )
                .await;
            back(&home, &org, &[("connected", &id)])
        }
        Err(e) => {
            let _ = store::coll(&state.records.db).update_one(doc! { "_id": &id }, doc! { "$set": { "status": Status::Error.as_str(), "statusMessage": crate::http::truncate(&e, 300) } }).await;
            back(&home, &org, &[("error", &e)])
        }
    }
}

/// Map settings of the organization's maps connection in use (nothing secret): the default, when active and
/// working.
async fn maps(
    State(state): State<AppState>,
    Extension(ext): Ext,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    state.org(&headers, &org).await?;
    let d = store::coll(&state.records.db)
        .find_one(doc! { "org": &org, "slot": "maps", "isDefault": true, "active": { "$ne": false }, "status": Status::Connected.as_str() })
        .await?;
    let config = d
        .and_then(|d| store::open(&ext.vault, &d).ok())
        .and_then(|c| adapters::browser_config(&c));
    Ok(Json(json!({ "map": config })))
}

async fn voice_answer(Query(q): Query<HashMap<String, String>>) -> Response {
    let get = |k: &str| q.get(k).map_or("", String::as_str);
    match crate::voice::answer(
        get("from"),
        get("to"),
        get("exp").parse().unwrap_or(0),
        get("rec") == "1",
        get("sig"),
    ) {
        Some(xml) => ([(header::CONTENT_TYPE, "application/xml")], xml).into_response(),
        None => (StatusCode::FORBIDDEN, "Invalid or expired call link.").into_response(),
    }
}
