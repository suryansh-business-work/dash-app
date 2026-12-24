//! What was said in a call, as the carrier keeps it. Carriers give a recording away only to their own account, so the
//! link a portal saves leads here: it is signed for one delivery, and the sound is fetched from the carrier each time
//! somebody listens. Nothing of it is stored on our side; without the connection the link is dead.

use crate::Integrations;
use crate::carrier::signed;
use crate::http::{Ctx, json_or_error};
use crate::messaging::exotel_host;
use crate::oauth::value_str;
use crate::store::{self, Conn};
use crate::voice;
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use mongodb::bson::{Bson, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

const PLAYED: Limit = Limit::per_minute(120, 600);
/// An hour of talk over a slow line.
const LISTENING: Duration = Duration::from_secs(1800);
/// What the player needs to jump around in the sound.
const PASSED_ON: [HeaderName; 3] = [
    header::CONTENT_LENGTH,
    header::CONTENT_RANGE,
    header::ACCEPT_RANGES,
];

pub fn routes(ext: Arc<Integrations>) -> Router<AppState> {
    Router::new()
        .route("/voice/recording/{delivery}/{key}", get(play))
        .layer(axum::Extension(ext))
}

/// Does this connection ask its carrier to record?
pub fn wanted(conn: &Conn) -> bool {
    conn.cfg("record_calls") == "yes"
}

/// Where the carrier keeps the recording of a call; nothing while it has none.
pub async fn find(ctx: &Ctx, c: &Conn, call: &str) -> Result<Option<String>, String> {
    let read = async |url: String, query: &[(&str, &str)]| {
        let req = signed(c, ctx.http.get(ctx.url(&url))).query(query);
        json_or_error(req.send().await.map_err(|e| e.to_string())?).await
    };
    let id = crate::storage::encode(call);
    let found = match c.provider.id.as_str() {
        "twilio-voice" => {
            let account = format!(
                "https://api.twilio.com/2010-04-01/Accounts/{}",
                c.cfg("account_sid")
            );
            let v = read(format!("{account}/Calls/{id}/Recordings.json"), &[]).await?;
            let sid = value_str(&v["recordings"][0]["sid"]);
            let sid = crate::storage::encode(&sid);
            (!sid.is_empty()).then(|| format!("{account}/Recordings/{sid}.mp3"))
        }
        "exotel" => {
            let account = c.cfg("account_sid");
            let url = format!("{}/v1/Accounts/{account}/Calls/{id}.json", exotel_host(c));
            let v = read(url, &[]).await?;
            Some(value_str(&v["Call"]["RecordingUrl"]))
        }
        "plivo-voice" | "vobiz" => {
            let host = if c.provider.id == "vobiz" {
                "https://api.vobiz.ai/api"
            } else {
                "https://api.plivo.com"
            };
            let url = format!("{host}/v1/Account/{}/Recording/", c.cfg("auth_id"));
            of_call(&read(url, &[("call_uuid", call)]).await?, call)
        }
        _ => None,
    };
    Ok(found.filter(|url| url.starts_with("https://")))
}

/// The recording of this very call in a list of them, wherever the carrier puts the list.
fn of_call(v: &Value, call: &str) -> Option<String> {
    let rows = ["objects", "recordings", "data"]
        .iter()
        .find_map(|k| v[*k].as_array())?;
    let row = rows.iter().find(|r| value_str(&r["call_uuid"]) == call)?;
    ["recording_url", "record_url"]
        .iter()
        .map(|k| value_str(&row[*k]))
        .find(|url| !url.is_empty())
}

/// The account's keys go to the carrier's own machines only: some keep the sound at a storage service.
fn own(c: &Conn, url: &str) -> bool {
    let host = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned));
    let of: &[&str] = match c.provider.id.as_str() {
        "twilio-voice" => &["twilio.com"],
        "exotel" => &["exotel.com", "exotel.in"],
        "vobiz" => &["vobiz.ai"],
        _ => &["plivo.com"],
    };
    host.is_some_and(|h| {
        of.iter()
            .any(|d| h == *d || h.strip_suffix(d).is_some_and(|rest| rest.ends_with('.')))
    })
}

fn gone() -> ApiError {
    ApiError::not_found("This recording is not there any more.")
}

async fn play(
    State(state): State<AppState>,
    axum::Extension(ext): axum::Extension<Arc<Integrations>>,
    Path((delivery, key)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let ip = client_ip(&headers);
    state
        .limiter
        .check("voice-recording", ip.as_deref(), &delivery, PLAYED)?;
    if !voice::recording_valid(&delivery, &key) {
        return Err(gone());
    }
    let records = &state.records;
    let row = records
        .coll(crate::dispatch::MODULE)
        .find_one(doc! { "_id": &delivery, "deletedAt": Bson::Null })
        .await?
        .ok_or_else(gone)?;
    let values = row.get_document("values").ok();
    let text = |k: &str| values.and_then(|v| v.get_str(k).ok()).unwrap_or_default();
    let which = doc! { "_id": text("connectionId"), "org": row.get_str("orgId").unwrap_or_default(), "active": { "$ne": false } };
    let found = store::coll(&records.db)
        .find_one(which)
        .await?
        .ok_or_else(gone)?;
    let conn = store::open(&ext.vault, &found).map_err(ApiError::bad_request)?;
    let call = [text("callId"), text("reference")]
        .into_iter()
        .find(|c| !c.is_empty())
        .ok_or_else(gone)?;
    let failed = |e: String| {
        tracing::warn!(org = %conn.org, connection = %conn.id, error = %e, "playing a recording failed");
        let text = "The carrier did not give the recording. Try again in a moment.";
        ApiError::new(StatusCode::BAD_GATEWAY, text)
    };
    let url = find(&ext.ctx, &conn, call)
        .await
        .map_err(failed)?
        .ok_or_else(gone)?;
    let mut req = ext.ctx.http.get(ext.ctx.url(&url)).timeout(LISTENING);
    if own(&conn, &url) {
        req = signed(&conn, req);
    }
    if let Some(range) = headers.get(header::RANGE).and_then(|r| r.to_str().ok()) {
        req = req.header("range", range);
    }
    let sound = req.send().await.map_err(|e| failed(e.to_string()))?;
    let status = sound.status();
    if !status.is_success() && status != StatusCode::RANGE_NOT_SATISFIABLE {
        return Err(failed(format!("answered {status}")));
    }
    let told = sound.headers().clone();
    let mut res = (status, Body::from_stream(sound.bytes_stream())).into_response();
    let out = res.headers_mut();
    for name in PASSED_ON {
        if let Some(v) = told.get(&name) {
            out.insert(name, v.clone());
        }
    }
    // Only ever sound, whatever the other side calls it.
    let kind = told
        .get(header::CONTENT_TYPE)
        .filter(|v| v.to_str().is_ok_and(|v| v.starts_with("audio/")));
    let mp3 = HeaderValue::from_static("audio/mpeg");
    out.insert(header::CONTENT_TYPE, kind.cloned().unwrap_or(mp3));
    out.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_recording_of_this_call() {
        let row = |call: &str, key: &str| json!({ "call_uuid": call, key: "https://x.example/a" });
        for (list, key) in [
            ("objects", "recording_url"),
            ("recordings", "record_url"),
            ("data", "recording_url"),
        ] {
            let v = json!({ list: [{ "call_uuid": "u0", key: "https://x.example/b" }, row("u1", key)] });
            assert_eq!(of_call(&v, "u1").unwrap(), "https://x.example/a");
            assert!(of_call(&v, "u2").is_none());
        }
        assert!(of_call(&json!({}), "u1").is_none());
        assert!(of_call(&json!({ "objects": [{ "call_uuid": "u1" }] }), "u1").is_none());
    }
}
