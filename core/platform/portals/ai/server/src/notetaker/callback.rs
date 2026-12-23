//! What the capture worker tells the portal: where a meeting stands, and each transcribed part of it. The route has no
//! session; the signature the worker puts on the request (see [`worker`]) is the proof, so a request without a good
//! one, or an old one, is refused before anything is read. News about a session that is no longer the meeting's, or
//! about a meeting that is gone, is answered with `ignored` so the worker does not keep telling it.

use super::engine::apply_view;
use super::store::{self, Part};
use super::transcript::{Line, MAX_LINES, clip};
use super::worker::{self, SIGNATURE, SessionView, TIMESTAMP};
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use serde_json::{Map, Value, json};

const CALLS: Limit = Limit::per_minute(1200, 6000);
const MAX_PARTS: i64 = 2000;
const MAX_PART_LINES: usize = 5000;

pub fn router() -> axum::Router<AppState> {
    axum::Router::new().route("/notetaker/worker/{org}/events", post(receive))
}

fn refused() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "This request is not signed.")
}

async fn receive(
    State(state): State<AppState>,
    Path(org): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    state.limiter.check(
        "notetaker-callback",
        client_ip(&headers).as_deref(),
        &org,
        CALLS,
    )?;
    let text = std::str::from_utf8(&body).map_err(|_| refused())?;
    let secret = worker::secret().ok_or_else(refused)?;
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
    };
    let seconds: i64 = header(TIMESTAMP).parse().map_err(|_| refused())?;
    let now = crate::util::now_ms() / 1000;
    if !worker::verify(
        &secret,
        seconds,
        "POST",
        &worker::callback_path(&org),
        text,
        header(SIGNATURE),
        now,
    ) {
        return Err(refused());
    }
    let event: Value =
        serde_json::from_str(text).map_err(|_| ApiError::bad_request("That is not JSON."))?;
    let session = event["session"].as_str().unwrap_or_default();
    let Some((id, _)) = session.rsplit_once('-') else {
        return Err(ApiError::bad_request("The event names no session."));
    };
    let done = match event["event"].as_str() {
        Some("status") => status(&state, &org, id, session, &event).await?,
        Some("segment") => segment(&state, &org, id, session, &event).await?,
        _ => {
            return Err(ApiError::bad_request(
                "The event is not one the portal knows.",
            ));
        }
    };
    Ok(Json(json!({ "ok": true, "ignored": !done })))
}

async fn status(
    state: &AppState,
    org: &str,
    id: &str,
    session: &str,
    event: &Value,
) -> ApiResult<bool> {
    let view: SessionView = serde_json::from_value(event.clone())
        .map_err(|_| ApiError::bad_request("That status is not readable."))?;
    match apply_view(&state.records, org, id, session, &view).await {
        Ok(_) => Ok(true),
        Err(e) if e.status == StatusCode::NOT_FOUND => Ok(false),
        Err(e) => Err(e),
    }
}

fn whole(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| {
        v.as_f64().filter(|n| n.is_finite()).map(|n| {
            #[allow(clippy::cast_possible_truncation)]
            let r = n.round() as i64;
            r
        })
    })
}

async fn segment(
    state: &AppState,
    org: &str,
    id: &str,
    session: &str,
    event: &Value,
) -> ApiResult<bool> {
    let records = &state.records;
    let Ok(meeting) = store::meeting(records, org, id).await else {
        return Ok(false);
    };
    let v = &meeting.values;
    let live = ["joining", "waiting-admission", "recording", "processing"]
        .contains(&crate::util::text_or(v, "status").as_str());
    if !live || crate::util::text(v, "sessionId").as_deref() != Some(session) {
        return Ok(false);
    }
    let index = whole(&event["index"])
        .filter(|i| (0..MAX_PARTS).contains(i))
        .ok_or_else(|| ApiError::bad_request("The part has no number."))?;
    let failed = event["status"].as_str() == Some("failed");
    let empty = Vec::new();
    let said = event["lines"].as_array().unwrap_or(&empty);
    if said.len() > MAX_PART_LINES {
        return Err(ApiError::bad_request("That part has too many lines."));
    }
    let have = store::count_lines(records, org, id).await?;
    let room = MAX_LINES.saturating_sub(usize::try_from(have).unwrap_or(0));
    let mut lines = Vec::new();
    for l in said.iter().take(room) {
        let text = clip(l["text"].as_str().unwrap_or_default());
        if text.is_empty() {
            continue;
        }
        lines.push(Line {
            seg: index,
            n: i64::try_from(lines.len()).unwrap_or(0),
            start_ms: whole(&l["startMs"]).filter(|n| *n >= 0),
            end_ms: whole(&l["endMs"]).filter(|n| *n >= 0),
            speaker: clip(l["speaker"].as_str().unwrap_or_default())
                .chars()
                .take(80)
                .collect(),
            text,
        });
    }
    let part = Part {
        index,
        start_ms: whole(&event["startMs"]).unwrap_or(0).max(0),
        seconds: event["seconds"]
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0)
            .unwrap_or(0.0),
        status: if failed { "failed" } else { "done" }.into(),
        audio_kept: event["audioKept"].as_bool().unwrap_or(false),
        done_at: crate::util::now_ms(),
        error: clip(event["error"].as_str().unwrap_or_default())
            .chars()
            .take(300)
            .collect(),
    };
    let total = store::put_part(records, org, id, &part, &lines).await?;
    let parts = i64::try_from(store::parts(records, org, id).await?.len()).unwrap_or(0);
    store::change(records, org, id, store::ACTOR, |_| {
        let mut set = Map::new();
        set.insert("segmentsDone".into(), parts.into());
        set.insert("transcriptLines".into(), total.into());
        set.insert("transcriptFrom".into(), "bot".into());
        Ok(set)
    })
    .await?;
    store::log(
        records,
        org,
        id,
        store::ACTOR,
        if failed { "part-failed" } else { "part-done" },
        &format!("part {index}, {} lines", lines.len()),
    )
    .await;
    Ok(true)
}
