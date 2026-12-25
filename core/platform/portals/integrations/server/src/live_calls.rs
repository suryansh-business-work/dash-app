//! Calls that are going on: what the carrier is told when it asks (`/api/voice/…`), which connections a portal may
//! call through, and hanging up for real.
//!
//! - `/voice/answer` connects the customer once the agent picked up; the signed link holds everything (`voice.rs`).
//! - `/voice/notice/{connection}/{key}` is what somebody hears before they are connected to a recorded call.
//! - `/voice/browser/{connection}/{key}` is asked when somebody calls from their browser. The carrier names who calls
//!   (the identity their calling token was made for): only a member who may call gets through, with the number set
//!   for them.
//! - `call.connections` and `call.end` are work a portal asks for (`ops.rs`).

use crate::carrier::signed;
use crate::http::{Ctx, json_or_error};
use crate::oauth::value_str;
use crate::providers::Category;
use crate::store::{self, Conn};
use crate::voice::{self, Dial, NOTHING};
use crate::{Integrations, dispatch, receipts, vobiz};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{RecordView, Records};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;

type Ext = axum::Extension<Arc<Integrations>>;
type Fields = HashMap<String, String>;

const ASKED: Limit = Limit::per_minute(600, 1200);

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/voice/answer", get(answer))
        .route("/voice/browser/{id}/{key}", get(browser).post(browser))
        .route("/voice/notice/{id}/{key}", get(notice).post(notice))
        .route("/voice/done", get(nothing).post(nothing))
        .layer(axum::Extension(ext))
}

fn call_xml(xml: String) -> Response {
    ([(header::CONTENT_TYPE, "application/xml")], xml).into_response()
}

async fn nothing() -> Response {
    call_xml(NOTHING.to_owned())
}

/// The connection whose address this is: `…/api/inbound/<id>/<token>`.
fn reporter(address: &str) -> &str {
    address.rsplit('/').nth(1).unwrap_or_default()
}

/// The agent picked up: the customer is dialled, and whoever watches the call hears that they ring now.
async fn answer(
    State(state): State<AppState>,
    axum::Extension(ext): Ext,
    Query(q): Query<Fields>,
) -> ApiResult<Response> {
    let of = |k: &str| q.get(k).cloned().unwrap_or_default();
    let dial = Dial {
        from: of("from"),
        to: of("to"),
        record: of("rec") == "1",
        notice: of("say"),
        report_to: of("cb"),
    };
    if !voice::valid(&dial, of("exp").parse().unwrap_or(0), &of("sig")) {
        return Ok((StatusCode::FORBIDDEN, "Invalid or expired call link.").into_response());
    }
    let reference = of("RequestUUID");
    if !dial.report_to.is_empty() && !reference.is_empty() {
        let said = json!({ "leg": "agent", "ref": &reference, "CallUUID": of("CallUUID"), "To": &dial.to });
        // The customer waits for the dial: what cannot be written down does not hold it up.
        if let Err(e) = tell(&state.records, &ext, reporter(&dial.report_to), &said).await {
            tracing::warn!(error = %e.message, "noting that a call was picked up failed");
        }
    }
    Ok(call_xml(voice::xml(&dial, &reference)))
}

/// The customer picked up a call that is recorded: what they hear before they are connected.
async fn notice(
    State(state): State<AppState>,
    axum::Extension(ext): Ext,
    Path((id, key)): Path<(String, String)>,
) -> ApiResult<Response> {
    let none = || ApiError::not_found("No such address.");
    if !voice::notice_valid(&id, &key) {
        return Err(none());
    }
    let found = store::coll(&state.records.db)
        .find_one(doc! { "_id": &id })
        .await?
        .ok_or_else(none)?;
    let conn = store::open(&ext.vault, &found).map_err(ApiError::bad_request)?;
    Ok(call_xml(voice::notice_xml(&conn)))
}

async fn tell(records: &Records, ext: &Integrations, id: &str, said: &Value) -> ApiResult<()> {
    let Some(d) = store::coll(&records.db)
        .find_one(doc! { "_id": id })
        .await?
    else {
        return Ok(());
    };
    let conn = store::open(&ext.vault, &d).map_err(ApiError::bad_request)?;
    receipts::apply(records, &conn, &receipts::read(&conn, said)).await?;
    Ok(())
}

/// Who calls: `sip:<identity>@registrar.vobiz.ai`, or the identity alone.
fn caller(from: &str) -> &str {
    let from = from.trim();
    let from = from.strip_prefix("sip:").unwrap_or(from);
    from.split('@').next().unwrap_or_default()
}

/// The number a browser asked for, as digits with the country code.
fn wanted(to: &str) -> Option<String> {
    let to = caller(to).trim_start_matches('+');
    let ok = (6..=15).contains(&to.len()) && to.chars().all(|c| c.is_ascii_digit());
    ok.then(|| to.to_owned())
}

/// A call from somebody's browser asks where to go.
async fn browser(
    State(state): State<AppState>,
    axum::Extension(ext): Ext,
    Path((id, key)): Path<(String, String)>,
    headers: HeaderMap,
    Query(mut q): Query<Fields>,
    body: Bytes,
) -> ApiResult<Response> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("voice-browser", ip.as_deref(), &id, ASKED)?;
    if !voice::browser_valid(&id, &key) {
        return Err(ApiError::not_found("No such address."));
    }
    q.extend(url::form_urlencoded::parse(&body).into_owned());
    let of = |k: &str| q.get(k).map_or("", String::as_str);
    let records = &state.records;
    let found = store::coll(&records.db)
        .find_one(doc! { "_id": &id, "provider": "vobiz", "active": { "$ne": false } })
        .await?
        .ok_or_else(|| ApiError::not_found("No such address."))?;
    let conn = store::open(&ext.vault, &found).map_err(ApiError::bad_request)?;
    let agent = vobiz::calling_agent(records, &conn, caller(of("From"))).await?;
    let (Some(agent), Some(to)) = (agent, wanted(of("To"))) else {
        tracing::warn!(org = %conn.org, connection = %conn.id, "a browser call was refused");
        return Ok(call_xml(NOTHING.to_owned()));
    };
    let dial = Dial {
        from: agent,
        to,
        record: conn.cfg("record_calls") == "yes",
        notice: voice::notice_url(&conn),
        report_to: String::new(),
    };
    Ok(call_xml(voice::xml(&dial, "")))
}

/// The calling connections a portal may use: the names and numbers, never a key.
pub async fn connections(records: &Records, org: &str, portal: &str) -> Result<Value, String> {
    let all: Vec<Document> = store::coll(&records.db)
        .find(doc! { "org": org, "slot": "voice" })
        .sort(doc! { "isDefault": -1, "createdAt": 1, "_id": 1 })
        .await
        .map_err(|e| e.to_string())?
        .try_collect()
        .await
        .map_err(|e| e.to_string())?;
    let usual = dispatch::pick(records, org, portal, portal, "voice")
        .await
        .ok()
        .and_then(|d| d.get_str("_id").ok().map(str::to_owned));
    let shown: Vec<Value> = all
        .iter()
        .filter(|d| dispatch::usable(d, portal, portal, "Calling").is_ok())
        .map(|d| {
            let s = |k: &str| d.get_str(k).unwrap_or_default();
            let provider = crate::providers::provider(s("provider"));
            let cfg = |k: &str| {
                d.get_document("config")
                    .ok()
                    .and_then(|c| c.get_str(k).ok())
                    .unwrap_or_default()
            };
            let from = [cfg("from"), cfg("caller_id")].into_iter().find(|n| !n.is_empty());
            json!({
                "id": s("_id"), "name": s("name"), "provider": provider.map_or(s("provider"), |p| p.name.as_str()),
                "from": from.unwrap_or_default(), "recording": cfg("record_calls") == "yes",
                "isDefault": Some(s("_id")) == usual.as_deref(),
                "browser": s("provider") == "vobiz" && !cfg("browser_app").is_empty(),
                "hangup": s("provider") != "exotel",
                "phases": s("provider") != "exotel",
            })
        })
        .collect();
    Ok(json!({ "connections": shown }))
}

async fn started(
    records: &Records,
    org: &str,
    portal: &str,
    record: &str,
) -> Result<RecordView, String> {
    records
        .find_by_source(org, dispatch::MODULE, &format!("{portal}.calls:{record}"))
        .await
        .map_err(|e| e.message)?
        .ok_or_else(|| "The call was not placed yet. Try again in a moment.".to_owned())
}

fn text(values: &Map<String, Value>, k: &str) -> String {
    values.get(k).map(value_str).unwrap_or_default()
}

/// The connection a portal's call went out through, and the carrier's id of it.
pub async fn going(
    records: &Records,
    org: &str,
    portal: &str,
    record: &str,
) -> Result<(String, String), String> {
    let d = started(records, org, portal, record).await?;
    let id = [text(&d.values, "callId"), text(&d.values, "reference")]
        .into_iter()
        .find(|s| !s.is_empty());
    match (text(&d.values, "connectionId"), id) {
        (conn, Some(id)) if !conn.is_empty() => Ok((conn, id)),
        _ => Err("This call never reached the carrier.".into()),
    }
}

/// Hangs up both legs. A call that is over already is what was wanted.
pub async fn end(ctx: &Ctx, conn: &Conn, call: &str) -> Result<Value, String> {
    if conn.provider.category != Category::Voice {
        return Err("This connection does not place calls.".into());
    }
    let id = crate::storage::encode(call);
    let account = crate::storage::encode(&conn.cfg("auth_id"));
    let req = match conn.provider.id.as_str() {
        "twilio-voice" => ctx
            .http
            .post(ctx.url(&format!(
                "https://api.twilio.com/2010-04-01/Accounts/{}/Calls/{id}.json",
                conn.cfg("account_sid")
            )))
            .form(&[("Status", "completed")]),
        "plivo-voice" => ctx.http.delete(ctx.url(&format!(
            "https://api.plivo.com/v1/Account/{account}/Call/{id}/"
        ))),
        "vobiz" => ctx.http.delete(ctx.url(&format!(
            "https://api.vobiz.ai/api/v1/Account/{account}/Call/{id}/"
        ))),
        _ => {
            return Err(format!(
                "{} has no way to hang up from here: hang up on your phone.",
                conn.provider.name
            ));
        }
    };
    let res = signed(conn, req).send().await.map_err(|e| e.to_string())?;
    match res.status().as_u16() {
        204 => Ok(json!({ "ended": true })),
        404 => Ok(json!({ "ended": true, "already": true })),
        _ => {
            json_or_error(res).await?;
            Ok(json!({ "ended": true }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_calls_and_whom() {
        assert_eq!(caller("sip:ab12_MA1@registrar.vobiz.ai"), "ab12_MA1");
        assert_eq!(caller("ab12_MA1"), "ab12_MA1");
        assert_eq!(wanted("+919876543210").unwrap(), "919876543210");
        assert_eq!(
            wanted("sip:919876543210@registrar.vobiz.ai").unwrap(),
            "919876543210"
        );
        for bad in ["", "12", "sip:bob@x", "9198765432101234"] {
            assert!(wanted(bad).is_none(), "{bad}");
        }
        assert_eq!(reporter("https://i.example/api/inbound/c1/t"), "c1");
        assert_eq!(reporter(""), "");
    }
}
