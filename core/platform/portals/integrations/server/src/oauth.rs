//! OAuth 2.0 authorization-code flow with each organization's own developer app, token refresh, and what each
//! provider needs after the exchange (Facebook Page token, long-lived Instagram/Threads tokens, account ids).

use crate::http::{Ctx, json_or_error};
use crate::pages;
use crate::providers::{self, OAuth, TokenAuth};
use crate::social_read::unified;
use crate::store::{self, Conn};
use crate::vault::{self, Vault};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mongodb::bson::doc;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub const META: &str = "v27.0";

pub fn spec(conn: &Conn) -> Result<&'static OAuth, String> {
    conn.provider
        .oauth
        .as_ref()
        .ok_or_else(|| format!("{} does not use OAuth", conn.provider.name))
}

fn with_tenant(url: &str, conn: &Conn) -> String {
    let tenant = conn.cfg("tenant");
    url.replace(
        "{tenant}",
        if tenant.is_empty() { "common" } else { &tenant },
    )
}

pub fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// The provider's consent page.
pub fn authorize_url(
    conn: &Conn,
    redirect: &str,
    state: &str,
    verifier: Option<&str>,
) -> Result<String, String> {
    // Unified login: Facebook's dialog with a login configuration, which holds the permissions itself.
    if unified(conn) {
        let dialog = format!("https://www.facebook.com/{META}/dialog/oauth");
        let mut url = url::Url::parse(&dialog).map_err(|e| e.to_string())?;
        url.query_pairs_mut()
            .append_pair("client_id", &conn.cfg("client_id"))
            .append_pair("config_id", conn.cfg("config_id").trim())
            .append_pair("redirect_uri", redirect)
            .append_pair("response_type", "code")
            .append_pair("state", state);
        return Ok(url.into());
    }
    let o = spec(conn)?;
    let mut scopes = pages::scopes(conn).unwrap_or_else(|| o.scopes.clone());
    scopes.extend(crate::mailbox::scope(conn).map(str::to_owned));
    scopes.extend(crate::warmup::scope(conn).map(str::to_owned));
    scopes.extend(crate::social::scopes(conn).iter().map(|s| (*s).to_owned()));
    scopes.extend(crate::drive::scope(conn).map(str::to_owned));
    let mut url = url::Url::parse(&with_tenant(&o.authorize, conn)).map_err(|e| e.to_string())?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("client_id", &conn.cfg("client_id"))
            .append_pair("redirect_uri", redirect)
            .append_pair("response_type", "code")
            .append_pair("scope", &scopes.join(&o.scope_separator))
            .append_pair("state", state);
        for (k, v) in &o.params {
            q.append_pair(k, v);
        }
        if let Some(v) = verifier {
            q.append_pair("code_challenge", &challenge(v))
                .append_pair("code_challenge_method", "S256");
        }
    }
    Ok(url.into())
}

/// The address every provider sends the browser back to.
pub fn redirect_uri(origin: &str) -> String {
    let origin = origin.trim_end_matches('/');
    format!("{origin}{}", providers::registry().redirect_path)
}

/// A sign-in somebody begins.
pub struct Start<'a> {
    /// Only this person can end it.
    pub by: &'a str,
    pub redirect: &'a str,
    /// The portal it began in, when that is another one.
    pub from: &'a str,
    /// The person agreed to email warm-up (the permission to change mail), which is kept once they consent.
    pub warmup: bool,
}

/// Remembers the sign-in of a connection (only the hash of its state, and its verifier sealed) and gives the address
/// of the provider's page. A sign-in that began before can no longer be ended.
pub async fn begin(
    vault: &Vault,
    db: &mongodb::Database,
    conn: &Conn,
    start: &Start<'_>,
) -> Result<String, String> {
    let state = vault::token(32);
    let verifier = spec(conn)?.pkce.then(|| vault::token(48));
    let url = authorize_url(conn, start.redirect, &state, verifier.as_deref())?;
    let mut pending = doc! { "state": hex::encode(Sha256::digest(state.as_bytes())), "by": start.by, "from": start.from, "at": store::now() };
    if start.warmup {
        pending.insert("warmup", true);
    }
    if let Some(v) = verifier {
        let mut m = Map::new();
        m.insert("verifier".into(), json!(v));
        let sealed = vault.seal(&m, &format!("oauth|{}", conn.id))?;
        pending.insert("verifier", store::binary(sealed));
    }
    store::coll(db)
        .update_one(
            doc! { "_id": &conn.id, "org": &conn.org },
            doc! { "$set": { "oauth": pending } },
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(url)
}

async fn token_call(ctx: &Ctx, conn: &Conn, params: Vec<(&str, String)>) -> Result<Value, String> {
    let o = spec(conn)?;
    // Unified login exchanges its code where Facebook does.
    let (address, auth) = if unified(conn) {
        let url = format!("https://graph.facebook.com/{META}/oauth/access_token");
        (url, &TokenAuth::Get)
    } else {
        (with_tenant(&o.token, conn), &o.token_auth)
    };
    let url = ctx.url(&address);
    let id = conn.cfg("client_id");
    let secret = conn.secret("client_secret");
    let req = match auth {
        TokenAuth::Get => {
            let mut p = params;
            p.push(("client_id", id));
            p.push(("client_secret", secret));
            ctx.http.get(url).query(&p)
        }
        TokenAuth::Basic => ctx
            .http
            .post(url)
            .basic_auth(id, Some(secret))
            .form(&params),
        TokenAuth::Post => {
            let mut p = params;
            p.push(("client_id", id));
            p.push(("client_secret", secret));
            ctx.http.post(url).form(&p)
        }
    };
    json_or_error(req.send().await.map_err(|e| e.to_string())?).await
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Stores a token response in the connection's secrets.
fn keep_tokens(conn: &mut Conn, tok: &Value) -> Result<(), String> {
    // Instagram answers {data: [{access_token, user_id}]} in some versions.
    let tok = tok.get("data").and_then(|d| d.get(0)).unwrap_or(tok);
    let access = tok
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or("the provider returned no access token")?;
    conn.secrets.insert("access_token".into(), json!(access));
    if let Some(r) = tok.get("refresh_token").and_then(Value::as_str) {
        conn.secrets.insert("refresh_token".into(), json!(r));
    }
    match tok.get("expires_in").and_then(Value::as_i64) {
        Some(s) => conn
            .secrets
            .insert("expires_at".into(), json!(now_secs() + s)),
        None => conn.secrets.remove("expires_at"),
    };
    conn.secrets.insert("token_at".into(), json!(now_secs()));
    // What Google says it granted: warm-up needs to know whether the permission to change mail is among it.
    if conn.provider.id == "gmail"
        && let Some(granted) = tok.get("scope").and_then(Value::as_str)
    {
        conn.account.insert("scope".into(), json!(granted));
    }
    if let Some(uid) = tok.get("user_id") {
        let uid = match uid {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        conn.account.insert("id".into(), json!(uid));
    }
    Ok(())
}

pub fn expires_at(conn: &Conn) -> Option<i64> {
    conn.secrets.get("expires_at").and_then(Value::as_i64)
}

async fn get_json(ctx: &Ctx, url: &str, token: &str) -> Result<Value, String> {
    json_or_error(
        ctx.http
            .get(ctx.url(url))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
}

/// Exchanges the code, then does what the provider needs to be ready to send.
pub async fn complete(
    ctx: &Ctx,
    conn: &mut Conn,
    code: &str,
    redirect: &str,
    verifier: Option<String>,
) -> Result<(), String> {
    let mut params = vec![
        ("grant_type", "authorization_code".to_owned()),
        ("code", code.trim_end_matches("#_").to_owned()),
        ("redirect_uri", redirect.to_owned()),
    ];
    if let Some(v) = verifier {
        params.push(("code_verifier", v));
    }
    let tok = token_call(ctx, conn, params).await?;
    keep_tokens(conn, &tok)?;
    finish(ctx, conn).await
}

/// After an exchange: long-lived tokens, Page tokens, account names.
async fn finish(ctx: &Ctx, conn: &mut Conn) -> Result<(), String> {
    let access = conn.secret("access_token");
    match conn.provider.id.as_str() {
        "facebook" => {
            let long = token_call(
                ctx,
                conn,
                vec![
                    ("grant_type", "fb_exchange_token".into()),
                    ("fb_exchange_token", access.clone()),
                ],
            )
            .await?;
            keep_tokens(conn, &long)?;
            pages::settle(ctx, conn).await?;
            conn.secrets.remove("expires_at"); // Page tokens from a long-lived user token do not expire.
        }
        "instagram" if unified(conn) => shared_account(ctx, conn).await?,
        "instagram" => {
            let url = ctx.url("https://graph.instagram.com/access_token");
            let long = json_or_error(
                ctx.http
                    .get(url)
                    .query(&[
                        ("grant_type", "ig_exchange_token"),
                        ("client_secret", &conn.secret("client_secret")),
                        ("access_token", &access),
                    ])
                    .send()
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .await?;
            keep_tokens(conn, &long)?;
            let me = get_json(
                ctx,
                &format!("https://graph.instagram.com/{META}/me?fields=user_id,username"),
                &conn.secret("access_token"),
            )
            .await?;
            conn.account
                .insert("id".into(), json!(value_str(&me["user_id"])));
            conn.account.insert("name".into(), me["username"].clone());
        }
        "threads" => {
            let url = ctx.url("https://graph.threads.com/access_token");
            let long = json_or_error(
                ctx.http
                    .get(url)
                    .query(&[
                        ("grant_type", "th_exchange_token"),
                        ("client_secret", &conn.secret("client_secret")),
                        ("access_token", &access),
                    ])
                    .send()
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .await?;
            keep_tokens(conn, &long)?;
            let me = get_json(
                ctx,
                "https://graph.threads.com/v1.0/me?fields=id,username",
                &conn.secret("access_token"),
            )
            .await?;
            conn.account
                .insert("id".into(), json!(value_str(&me["id"])));
            conn.account.insert("name".into(), me["username"].clone());
        }
        "linkedin" if pages::company(conn) => pages::settle(ctx, conn).await?,
        _ => {
            crate::adapters::identify(ctx, conn).await?;
        }
    }
    Ok(())
}

/// Unified login's token belongs to a system user of the business, which is not the account: the Instagram accounts
/// shared with the app are listed, and the named one, or else the first, is connected.
async fn shared_account(ctx: &Ctx, conn: &mut Conn) -> Result<(), String> {
    let url = format!(
        "https://graph.facebook.com/{META}/me/assigned_instagram_accounts?fields=id,username"
    );
    let list = get_json(ctx, &url, &conn.secret("access_token")).await?;
    let wanted = conn.cfg("username");
    let wanted = wanted.trim().trim_start_matches('@');
    let account = list["data"]
        .as_array()
        .and_then(|all| {
            all.iter().find(|a| {
                wanted.is_empty() || value_str(&a["username"]).eq_ignore_ascii_case(wanted)
            })
        })
        .ok_or(
            "Meta shared no such Instagram account with the app. Press Authorize again and pick the account, and check that the login configuration has it as an asset.",
        )?;
    conn.account
        .insert("id".into(), json!(value_str(&account["id"])));
    conn.account
        .insert("name".into(), account["username"].clone());
    Ok(())
}

pub fn value_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// A usable access token, refreshed when it expires within 5 minutes. Returns whether secrets changed.
pub async fn access_token(ctx: &Ctx, conn: &mut Conn) -> Result<(String, bool), String> {
    let token = conn.secret("access_token");
    if token.is_empty() {
        return Err(format!(
            "{} is not authorized yet: open Integrations and press Authorize.",
            conn.name
        ));
    }
    let Some(exp) = expires_at(conn) else {
        return Ok((token, false));
    };
    let now = now_secs();
    let soon = exp - now < 300;
    match conn.provider.id.as_str() {
        // Long-lived 60-day tokens: refresh once they are a day old and within a week of expiry.
        "instagram" | "threads"
            if !unified(conn)
                && exp - now < 7 * 86_400
                && now
                    - conn
                        .secrets
                        .get("token_at")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                    > 86_400 =>
        {
            let (url, grant) = if conn.provider.id == "instagram" {
                (
                    "https://graph.instagram.com/refresh_access_token",
                    "ig_refresh_token",
                )
            } else {
                (
                    "https://graph.threads.com/refresh_access_token",
                    "th_refresh_token",
                )
            };
            let tok = json_or_error(
                ctx.http
                    .get(ctx.url(url))
                    .query(&[("grant_type", grant), ("access_token", &token)])
                    .send()
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .await?;
            keep_tokens(conn, &tok)?;
            Ok((conn.secret("access_token"), true))
        }
        _ if !soon => Ok((token, false)),
        _ => {
            let refresh = conn.secret("refresh_token");
            if refresh.is_empty() {
                return Err(format!(
                    "The {} authorization expired: press Authorize again.",
                    conn.provider.name
                ));
            }
            let tok = token_call(
                ctx,
                conn,
                vec![
                    ("grant_type", "refresh_token".into()),
                    ("refresh_token", refresh),
                ],
            )
            .await?;
            keep_tokens(conn, &tok)?;
            Ok((conn.secret("access_token"), true))
        }
    }
}
