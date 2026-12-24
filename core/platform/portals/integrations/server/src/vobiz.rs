//! Vobiz, beyond sending: its **applications** (where Vobiz asks what to do with a call), its **numbers** (which
//! application answers each), and which **agents** may call from their browser or phone.
//!
//! Applications and numbers are read from Vobiz each time; nothing is copied here. A change (`vobiz.app-save`,
//! `vobiz.attach`, `vobiz.detach`) needs `confirm: true`, is written to the Deliveries, and an application is never
//! deleted from here. The agents' side is the settings and the state each client last reported: who may call, from
//! which number, and whether their client is signed in. Portals ask for a member's calling token
//! (`vobiz.browser-token`, outgoing calls through the connection's browser application) and report a client's
//! presence (`vobiz.presence`) through `agent_work`.

use crate::access;
use crate::http::{Ctx, json_or_error, truncate};
use crate::oauth::value_str;
use crate::store::Conn;
use crate::{Integrations, ops};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mongodb::bson::{DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use portal_engine::tenancy;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const API: &str = "https://api.vobiz.ai/api/v1";
const PER_PAGE: usize = 100;
const PAGES: usize = 20;
const SETTINGS: &str = "_calling_agents";
const PRESENCE: &str = "_calling_presence";
/// Clients report at least every five minutes; two missed reports read as offline.
const STALE_MS: i64 = 11 * 60_000;
const PLATFORMS: [&str; 3] = ["web", "android", "ios"];

fn auth(ctx: &Ctx, conn: &Conn, path: &str, method: reqwest::Method) -> crate::http::Req {
    ctx.http
        .request(
            method,
            ctx.url(&format!("{API}/Account/{}{path}", conn.cfg("auth_id"))),
        )
        .header("X-Auth-ID", conn.cfg("auth_id"))
        .header("X-Auth-Token", conn.secret("auth_token"))
}

async fn send(req: crate::http::Req) -> Result<Value, String> {
    json_or_error(req.send().await.map_err(|e| e.to_string())?)
        .await
        .map_err(|e| format!("Vobiz: {e}"))
}

fn rows<'a>(v: &'a Value, keys: &[&str]) -> Vec<&'a Value> {
    keys.iter()
        .find_map(|k| v[*k].as_array())
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

fn app(v: &Value) -> Value {
    let first = |keys: &[&str]| {
        keys.iter()
            .map(|k| value_str(&v[*k]))
            .find(|s| !s.is_empty())
            .unwrap_or_default()
    };
    let flag = |k: &str| v[k] == json!(true) || value_str(&v[k]).eq_ignore_ascii_case("true");
    json!({ "id": first(&["app_id", "application_id", "id"]), "name": first(&["app_name", "name"]),
        "answerUrl": value_str(&v["answer_url"]), "answerMethod": value_str(&v["answer_method"]),
        "hangupUrl": value_str(&v["hangup_url"]), "hangupMethod": value_str(&v["hangup_method"]),
        "fallbackUrl": value_str(&v["fallback_answer_url"]), "fallbackMethod": value_str(&v["fallback_method"]),
        "publicUri": flag("public_uri"), "defaultEndpointApp": flag("default_endpoint_app") })
}

async fn numbers(ctx: &Ctx, conn: &Conn) -> Result<Vec<Value>, String> {
    let mut all = Vec::new();
    for page in 1..=PAGES {
        let req = auth(ctx, conn, "/numbers", reqwest::Method::GET).query(&[
            ("page", page.to_string()),
            ("per_page", PER_PAGE.to_string()),
        ]);
        let body = send(req).await?;
        let list = rows(&body, &["items", "data", "objects", "numbers"]);
        all.extend(list.iter().map(|r| {
            let n = [value_str(&r["e164"]), value_str(&r["number"])].into_iter().find(|s| !s.is_empty()).unwrap_or_default();
            json!({ "number": n, "appId": Some(value_str(&r["application_id"])).filter(|s| !s.is_empty()) })
        }));
        if list.len() < PER_PAGE {
            break;
        }
    }
    Ok(all)
}

fn confirmed(args: &Value, what: &str) -> Result<(), String> {
    if args["confirm"] == json!(true) {
        Ok(())
    } else {
        Err(format!("{what} changes Vobiz: confirm it first."))
    }
}

/// An https address that is for the world to reach: no key in it.
fn hook(args: &Value, key: &str, label: &str, needed: bool) -> Result<String, String> {
    let given = ops::text(args, key);
    if given.is_empty() {
        return if needed {
            Err(format!("Write the {label} address."))
        } else {
            Ok(given)
        };
    }
    match url::Url::parse(&given) {
        Ok(u) if u.scheme() == "https" && u.username().is_empty() && u.password().is_none() => {
            Ok(given)
        }
        _ => Err(format!(
            "The {label} address has to be an https web address without a key in it."
        )),
    }
}

fn number(args: &Value) -> Result<String, String> {
    let n = ops::text(args, "number");
    let digits = n.trim_start_matches('+');
    if (8..=15).contains(&digits.len()) && digits.chars().all(|c| c.is_ascii_digit()) {
        Ok(format!("+{digits}"))
    } else {
        Err("Write the number with its country code, like +919876543210.".into())
    }
}

async fn save_app(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    confirmed(args, "Saving an application")?;
    let name = ops::text(args, "name");
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("The name may hold only letters, digits, - and _ (at most 64).".into());
    }
    let method = if ops::text(args, "method").eq_ignore_ascii_case("get") {
        "GET"
    } else {
        "POST"
    };
    let body = json!({
        "app_name": name, "answer_url": hook(args, "answerUrl", "answer", true)?, "answer_method": method,
        "hangup_url": hook(args, "hangupUrl", "hangup", false)?, "hangup_method": method,
        "fallback_answer_url": hook(args, "fallbackUrl", "fallback", false)?, "fallback_method": method,
        "public_uri": args["publicUri"] == json!(true), "default_endpoint_app": args["defaultEndpointApp"] == json!(true),
    });
    let id = ops::text(args, "id");
    let path = if id.is_empty() {
        "/Application/".to_owned()
    } else {
        format!("/Application/{}/", crate::storage::encode(&id))
    };
    let saved = send(auth(ctx, conn, &path, reqwest::Method::POST).json(&body)).await?;
    let new_id = if id.is_empty() {
        [
            value_str(&saved["app_id"]),
            value_str(&saved["application_id"]),
        ]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_default()
    } else {
        id
    };
    if new_id.is_empty() {
        return Err(
            "Vobiz saved the application but did not say its id. Read the list again.".into(),
        );
    }
    Ok(
        json!({ "app": { "id": new_id, "name": name, "answerUrl": body["answer_url"], "method": method } }),
    )
}

/// Makes the application browser calls go through (or puts its address right) and names it on the connection.
async fn browser_setup(
    ctx: &Ctx,
    records: &Records,
    conn: &mut Conn,
    args: &Value,
) -> Result<Value, String> {
    let url = crate::voice::browser_url(&conn.id)
        .ok_or("Calling is not set up on this server (PUBLIC_ORIGIN).")?;
    let saved = save_app(
        ctx,
        conn,
        &json!({ "id": conn.cfg("browser_app"), "name": "dashapp-browser", "answerUrl": url, "confirm": args["confirm"] }),
    )
    .await?;
    let id = value_str(&saved["app"]["id"]);
    crate::store::coll(&records.db)
        .update_one(
            doc! { "_id": &conn.id },
            doc! { "$set": { "config.browser_app": &id } },
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(saved)
}

/// The number shown for the member with this identity; nothing when nobody has it who may call.
pub async fn calling_agent(records: &Records, conn: &Conn, who: &str) -> ApiResult<Option<String>> {
    use futures::TryStreamExt;
    let may: Vec<Document> = records
        .db
        .collection::<Document>(SETTINGS)
        .find(doc! { "org": &conn.org, "enabled": true })
        .await?
        .try_collect()
        .await?;
    let account = conn.cfg("auth_id");
    let found = may.iter().find(|d| {
        let email = d.get_str("email").unwrap_or_default();
        identity(&conn.org, email, &account) == who
    });
    let Some(d) = found else { return Ok(None) };
    // Who left the organization keeps the setting, but not the line.
    let email = d.get_str("email").unwrap_or_default();
    let members = tenancy::members(&records.db, &conn.org)
        .await
        .map_err(|e| ApiError::internal(&e))?;
    if !members.iter().any(|m| m.email.eq_ignore_ascii_case(email)) {
        return Ok(None);
    }
    Ok(Some(number_of(d, conn)))
}

/// The number a member calls from: their own, or the connection's.
fn number_of(setting: &Document, conn: &Conn) -> String {
    match setting.get_str("callerId").unwrap_or_default() {
        "" => conn.cfg("from"),
        own => own.to_owned(),
    }
}

pub async fn work(
    ext: &Integrations,
    records: &Records,
    conn: &mut Conn,
    kind: &str,
    args: &Value,
) -> Result<Value, String> {
    if conn.provider.id != "vobiz" {
        return Err(format!(
            "{} has no applications or numbers to manage here.",
            conn.provider.name
        ));
    }
    let ctx = &ext.ctx;
    match kind {
        "vobiz.apps" => {
            let body = send(auth(ctx, conn, "/Application/", reqwest::Method::GET)).await?;
            let list = numbers(ctx, conn).await.unwrap_or_default();
            let apps: Vec<Value> = rows(&body, &["objects", "data", "applications", "items"])
                .into_iter()
                .map(|a| {
                    let mut a = app(a);
                    let mine: Vec<&Value> = list
                        .iter()
                        .filter(|n| n["appId"] == a["id"])
                        .map(|n| &n["number"])
                        .collect();
                    a["numbers"] = json!(mine);
                    a
                })
                .collect();
            Ok(json!({ "apps": apps }))
        }
        "vobiz.app-save" => save_app(ctx, conn, args).await,
        "vobiz.browser-setup" => browser_setup(ctx, records, conn, args).await,
        "vobiz.numbers" => {
            let list = numbers(ctx, conn).await?;
            let apps = send(auth(ctx, conn, "/Application/", reqwest::Method::GET))
                .await
                .unwrap_or(Value::Null);
            let named: Vec<Value> = rows(&apps, &["objects", "data", "applications", "items"])
                .into_iter()
                .map(app)
                .collect();
            let list: Vec<Value> = list
                .into_iter()
                .map(|mut n| {
                    n["appName"] = named
                        .iter()
                        .find(|a| a["id"] == n["appId"])
                        .map_or(Value::Null, |a| a["name"].clone());
                    n
                })
                .collect();
            Ok(json!({ "numbers": list }))
        }
        "vobiz.attach" => {
            confirmed(args, "Attaching a number")?;
            let (n, id) = (number(args)?, ops::text(args, "appId"));
            if id.is_empty() {
                return Err("Choose the application.".into());
            }
            let path = format!("/numbers/{}/application", crate::storage::encode(&n));
            send(
                auth(ctx, conn, &path, reqwest::Method::POST)
                    .json(&json!({ "application_id": id })),
            )
            .await?;
            Ok(json!({ "number": n, "appId": id }))
        }
        "vobiz.detach" => {
            confirmed(args, "Detaching a number")?;
            let n = number(args)?;
            let path = format!("/numbers/{}/application", crate::storage::encode(&n));
            send(auth(ctx, conn, &path, reqwest::Method::DELETE)).await?;
            Ok(json!({ "number": n, "appId": null }))
        }
        _ => Err("Vobiz cannot do this.".into()),
    }
}

/* ----------------------------------- agents ---------------------------------- */

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/calling/agents", get(agents))
        .route("/o/{org}/calling/agents/{email}", put(set_agent))
        .route("/o/{org}/calling/presence", post(report))
        .route("/o/{org}/calling/me", get(me))
}

/// What a client registers as: stable for the person, and the same in every portal.
pub fn identity(org: &str, email: &str, auth_id: &str) -> String {
    let h = Sha256::digest(format!("{org}|{}", email.to_lowercase()).as_bytes());
    format!("{}_{auth_id}", hex::encode(&h[..8]))
}

async fn auth_id(records: &Records, org: &str) -> String {
    let found = crate::store::coll(&records.db)
        .find_one(doc! { "org": org, "provider": "vobiz", "isDefault": true })
        .await;
    found
        .ok()
        .flatten()
        .and_then(|d| {
            d.get_document("config")
                .ok()
                .and_then(|c| c.get_str("auth_id").ok().map(str::to_owned))
        })
        .unwrap_or_default()
}

fn key(org: &str, email: &str) -> String {
    format!("{org}|{}", email.to_lowercase())
}

async fn setting(records: &Records, org: &str, email: &str) -> ApiResult<Document> {
    let found = records
        .db
        .collection::<Document>(SETTINGS)
        .find_one(doc! { "_id": key(org, email) })
        .await?;
    Ok(found.unwrap_or_default())
}

fn shown(d: &Document) -> Value {
    json!({ "enabled": d.get_bool("enabled").unwrap_or(false), "callerId": d.get_str("callerId").unwrap_or_default() })
}

async fn clients(records: &Records, org: &str, email: &str) -> ApiResult<Vec<Value>> {
    use futures::TryStreamExt;
    let all: Vec<Document> = records
        .db
        .collection::<Document>(PRESENCE)
        .find(doc! { "org": org, "email": email.to_lowercase() })
        .await?
        .try_collect()
        .await?;
    let now = DateTime::now().timestamp_millis();
    Ok(all
        .iter()
        .map(|d| {
            let at = d.get_datetime("lastSeenAt").map_or(0, |t| t.timestamp_millis());
            json!({ "platform": d.get_str("platform").unwrap_or_default(), "registered": d.get_bool("registered").unwrap_or(false) && now - at < STALE_MS,
                "error": d.get_str("error").unwrap_or_default(), "lastSeenAt": at })
        })
        .collect())
}

/// Every member with the calling setting and what their clients last said.
pub async fn agent_list(records: &Records, org: &str) -> ApiResult<Vec<Value>> {
    let members = tenancy::members(&records.db, org)
        .await
        .map_err(|e| ApiError::internal(&e))?;
    let id = auth_id(records, org).await;
    let mut out = Vec::new();
    for m in members {
        let mut v = shown(&setting(records, org, &m.email).await?);
        v["email"] = json!(m.email);
        v["role"] = json!(m.role);
        v["identity"] = json!(identity(org, &m.email, &id));
        v["clients"] = json!(clients(records, org, &m.email).await?);
        out.push(v);
    }
    Ok(out)
}

/// Lets a member call, from which number.
pub async fn set_agent_setting(
    records: &Records,
    org: &str,
    email: &str,
    enabled: bool,
    caller: &str,
    by: &str,
) -> ApiResult<Value> {
    let email = email.trim().to_lowercase();
    let members = tenancy::members(&records.db, org)
        .await
        .map_err(|e| ApiError::internal(&e))?;
    if !members.iter().any(|m| m.email.eq_ignore_ascii_case(&email)) {
        return Err(ApiError::bad_request(format!(
            "{email} is not a member of this organization."
        )));
    }
    let digits = caller.trim().trim_start_matches('+');
    if !digits.is_empty()
        && !((8..=15).contains(&digits.len()) && digits.chars().all(|c| c.is_ascii_digit()))
    {
        return Err(ApiError::bad_request(
            "Write the number with its country code, like +919876543210.",
        ));
    }
    let caller = if digits.is_empty() {
        String::new()
    } else {
        format!("+{digits}")
    };
    records
        .db
        .collection::<Document>(SETTINGS)
        .update_one(
            doc! { "_id": key(org, &email) },
            doc! { "$set": { "org": org, "email": &email, "enabled": enabled, "callerId": &caller, "updatedAt": DateTime::now(), "by": by } },
        )
        .upsert(true)
        .await?;
    Ok(json!({ "email": email, "enabled": enabled, "callerId": caller }))
}

async fn agents(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    access::manager_of(&state, &headers, &org, "voice").await?;
    Ok(Json(
        json!({ "agents": agent_list(&state.records, &org).await? }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Agent {
    enabled: bool,
    #[serde(default)]
    caller_id: String,
}

async fn set_agent(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, email)): Path<(String, String)>,
    Json(b): Json<Agent>,
) -> ApiResult<Json<Value>> {
    let (user, _) = access::manager_of(&state, &headers, &org, "voice").await?;
    Ok(Json(
        set_agent_setting(
            &state.records,
            &org,
            &email,
            b.enabled,
            &b.caller_id,
            &user.email,
        )
        .await?,
    ))
}

async fn me(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (user, _) = state.org(&headers, &org).await?;
    let mut v = shown(&setting(&state.records, &org, &user.email).await?);
    v["identity"] = json!(identity(
        &org,
        &user.email,
        &auth_id(&state.records, &org).await
    ));
    Ok(Json(v))
}

#[derive(Deserialize)]
struct Report {
    platform: String,
    registered: bool,
    #[serde(default)]
    error: String,
}

/// A client says whether it is signed in to calling. Only for oneself, and only when calling is switched on.
async fn report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(b): Json<Report>,
) -> ApiResult<Json<Value>> {
    let (user, _) = state.org(&headers, &org).await?;
    let platform = b.platform.to_lowercase();
    if !PLATFORMS.contains(&platform.as_str()) {
        return Err(ApiError::bad_request(
            "The platform is web, android or ios.",
        ));
    }
    if !setting(&state.records, &org, &user.email)
        .await?
        .get_bool("enabled")
        .unwrap_or(false)
    {
        return Err(ApiError::forbidden("Calling is not switched on for you."));
    }
    save_presence(
        &state.records,
        &org,
        &user.email,
        &platform,
        b.registered,
        &b.error,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

async fn save_presence(
    records: &Records,
    org: &str,
    email: &str,
    platform: &str,
    registered: bool,
    error: &str,
) -> ApiResult<()> {
    let email = email.to_lowercase();
    records
        .db
        .collection::<Document>(PRESENCE)
        .update_one(
            doc! { "_id": format!("{}|{platform}", key(org, &email)) },
            doc! { "$set": { "org": org, "email": &email, "platform": platform, "registered": registered,
                "error": truncate(error.trim(), 200), "lastSeenAt": DateTime::now() } },
        )
        .upsert(true)
        .await?;
    Ok(())
}

/// How long a browser calling token lasts (Vobiz takes 3 minutes to 24 hours); `nbf` sits a minute back for clocks
/// that run slow.
const TOKEN_SECONDS: i64 = 4 * 3600;

/// Work a portal asks for one of its people (`by`): a short-lived token to call from their browser
/// (`vobiz.browser-token`), and whether their browser is signed in (`vobiz.presence`). Both only when calling is
/// switched on for them; a token only when the connection names the application browser calls go through.
pub async fn agent_work(
    ext: &Integrations,
    records: &Records,
    conn: &Conn,
    by: &str,
    kind: &str,
    args: &Value,
) -> Result<Value, String> {
    if conn.provider.id != "vobiz" {
        return Err(format!(
            "{} does not offer calling from the browser.",
            conn.provider.name
        ));
    }
    let s = setting(records, &conn.org, by)
        .await
        .map_err(|e| e.message)?;
    if !s.get_bool("enabled").unwrap_or(false) {
        return Err("Calling is not switched on for you. An admin switches it on in Integrations › Calling.".into());
    }
    if kind == "vobiz.presence" {
        let platform = ops::text(args, "platform").to_lowercase();
        if !PLATFORMS.contains(&platform.as_str()) {
            return Err("The platform is web, android or ios.".into());
        }
        let registered = args["registered"].as_bool().unwrap_or(false);
        save_presence(
            records,
            &conn.org,
            by,
            &platform,
            registered,
            &ops::text(args, "error"),
        )
        .await
        .map_err(|e| e.message)?;
        return Ok(json!({ "ok": true }));
    }
    let app = conn.cfg("browser_app");
    if app.is_empty() {
        return Err("Calling from the browser needs the Vobiz application browser calls go through: an admin sets it up in Integrations › Calling.".into());
    }
    let account = conn.cfg("auth_id");
    let who = identity(&conn.org, by, &account);
    let sub = who.split('_').next().unwrap_or_default().to_owned();
    let now = DateTime::now().timestamp_millis() / 1000;
    let exp = now + TOKEN_SECONDS;
    let body = json!({ "iss": account, "sub": sub, "nbf": now - 60, "exp": exp,
        "per": { "voice": { "incoming_allow": false, "outgoing_allow": true } }, "app": app });
    let v = send(auth(&ext.ctx, conn, "/JWT/Token/", reqwest::Method::POST).json(&body)).await?;
    let token = value_str(&v["token"]);
    if token.is_empty() {
        return Err("Vobiz did not issue a calling token.".into());
    }
    Ok(json!({
        "token": token, "identity": who,
        "expiresAt": DateTime::from_millis(exp * 1000).try_to_rfc3339_string().unwrap_or_default(),
        "callerId": number_of(&s, conn),
    }))
}
