//! Sign-in with Truecaller on a phone's browser. The page opens Truecaller's app with a number it made up (the request
//! id) and the app key; the person says yes there; Truecaller tells our address, which is set once at Truecaller; and
//! the page's portal asks who it was with the lookup `sign-in-truecaller`, JSON `{ requestId }`, every few seconds.
//!
//! The answer is `{ status }` while it is `waiting` or `started` (the app is open), `rejected` when the person said no,
//! or `{ status: "done", provider, id, phone, name, email }`, once. The phone number is proven by Truecaller, the email
//! address is not. Android only: Truecaller has no such thing for iPhones.

use crate::Integrations;
use crate::http::Ctx;
use crate::lookups::{Fault, read};
use crate::oauth::value_str;
use crate::services::no;
use crate::store::{self, Conn};
use crate::vault::Vault;
use crate::voice;
use crate::webhooks::{expires, expiry};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use mongodb::Database;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;

pub const KIND: &str = "sign-in-truecaller";
/// What Truecaller told and nobody asked for yet.
const TOLD: &str = "_truecaller";
const KEPT: Duration = Duration::from_secs(600);
const CALLED: Limit = Limit::per_minute(300, 6000);

pub async fn init(db: &Database) -> mongodb::error::Result<()> {
    expires(db, TOLD).await
}

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/truecaller/{id}/{key}", post(called))
        .layer(axum::Extension(ext))
}

/// A request id is a secret of the page that made it up: only its hash is kept.
fn row(conn: &str, request: &str) -> String {
    let hash = Sha256::digest(request.as_bytes());
    format!("{conn}|{}", hex::encode(hash))
}

fn long_enough(request: &str) -> bool {
    (16..=64).contains(&request.len())
}

/// The profile is read at Truecaller's own machines only, whatever address the post names.
fn theirs(endpoint: &str) -> bool {
    url::Url::parse(endpoint).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str()
                .is_some_and(|h| h == "truecaller.com" || h.ends_with(".truecaller.com"))
    })
}

/// Truecaller tells how a request stands. It wants a quick answer, so nothing is asked back here.
async fn called(
    State(state): State<AppState>,
    axum::Extension(ext): axum::Extension<Arc<Integrations>>,
    Path((id, key)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    let ip = client_ip(&headers);
    state
        .limiter
        .check("truecaller", ip.as_deref(), &id, CALLED)?;
    let db = &state.records.db;
    let which = doc! { "_id": &id, "provider": "truecaller-login", "active": { "$ne": false } };
    let known =
        voice::truecaller_valid(&id, &key) && store::coll(db).count_documents(which).await? > 0;
    let request = value_str(&v["requestId"]);
    if !known || !long_enough(&request) {
        return Err(ApiError::not_found("No such address."));
    }
    let row = row(&id, &request);
    let (token, endpoint) = (value_str(&v["accessToken"]), value_str(&v["endpoint"]));
    let mut set = doc! { "expireAt": expiry(KEPT) };
    if !token.is_empty() && theirs(&endpoint) {
        let mut keep = Map::new();
        keep.insert("token".into(), json!(token));
        keep.insert("endpoint".into(), json!(endpoint));
        let sealed = ext.vault.seal(&keep, &format!("truecaller|{row}"));
        let sealed = sealed.map_err(ApiError::bad_request)?;
        set.insert("status", "done");
        set.insert("who", store::binary(sealed));
    } else {
        set.insert(
            "status",
            match value_str(&v["status"]).as_str() {
                "flow_invoked" => "started",
                "user_rejected" | "use_another_number" => "rejected",
                _ => return Ok(Json(json!({ "ok": true }))),
            },
        );
    }
    // The posts may overtake each other: what is settled stays.
    let open = doc! { "_id": &row, "status": { "$nin": ["done", "rejected"] } };
    let kept = db
        .collection::<Document>(TOLD)
        .update_one(open, doc! { "$set": set })
        .upsert(true)
        .await;
    match kept {
        Err(e) if !store::duplicate(&e) => Err(e.into()),
        _ => Ok(Json(json!({ "ok": true }))),
    }
}

/// Who it was, for the portal whose page made the request up.
pub async fn answer(
    ctx: &Ctx,
    vault: &Vault,
    db: &Database,
    conn: &Conn,
    query: &str,
) -> Result<Value, Fault> {
    let v: Value = serde_json::from_str(query).unwrap_or_default();
    let request = value_str(&v["requestId"]);
    if !long_enough(&request) {
        return Err(no(
            "Ask with the request id of the page, 16 to 64 characters.",
        ));
    }
    let row = row(&conn.id, &request);
    let told = db.collection::<Document>(TOLD);
    let found = told.find_one(doc! { "_id": &row }).await;
    let Some(d) = found.map_err(|e| e.to_string())? else {
        return Ok(json!({ "status": "waiting" }));
    };
    let status = d.get_str("status").unwrap_or_default();
    if status != "done" {
        return Ok(json!({ "status": status }));
    }
    // Once: the same request signs nobody in twice.
    let taken = told.delete_one(doc! { "_id": &row }).await;
    if taken.map_err(|e| e.to_string())?.deleted_count == 0 {
        return Ok(json!({ "status": "waiting" }));
    }
    let sealed = d.get_binary_generic("who").map_err(|e| e.to_string())?;
    let who = vault.open(sealed, &format!("truecaller|{row}"))?;
    let of = |k: &str| who.get(k).map(value_str).unwrap_or_default();
    let ask = ctx.http.get(ctx.url(&of("endpoint")));
    let p = read(&conn.provider.name, ask.bearer_auth(of("token"))).await?;
    let digits: String = value_str(&p["phoneNumbers"][0])
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    if digits.is_empty() {
        return Err(no("Truecaller did not say who it is."));
    }
    let name = [
        value_str(&p["name"]["first"]),
        value_str(&p["name"]["last"]),
    ];
    let name = name.join(" ").trim().to_owned();
    let id = [&p["userId"], &p["id"]].map(value_str);
    let id = id.into_iter().find(|i| !i.is_empty());
    let email = value_str(&p["onlineIdentities"]["email"]);
    let email = (!email.is_empty()).then_some(email);
    Ok(
        json!({ "status": "done", "provider": "truecaller", "id": id, "phone": format!("+{digits}"), "name": name,
        "email": email, "emailVerified": false }),
    )
}

/// Truecaller has no way to try a key: what is left to do there is told instead.
pub fn test(conn: &Conn) -> Result<String, String> {
    let url = voice::truecaller_url(&conn.id)
        .ok_or("Truecaller needs this server's public address (PUBLIC_ORIGIN).")?;
    Ok(format!(
        "Truecaller cannot try a key from here. Set this callback address for the app at Truecaller, then sign in once from an Android phone: {url}"
    ))
}
