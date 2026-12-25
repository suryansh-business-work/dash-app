//! Pictures uploaded in the other portals, checked as they come: with "Check pictures as they are uploaded" on, every
//! portal's news of a new picture (`<portal>.files.created`) makes an upload check that waits, and [`crate::scan`] looks
//! at it like at any other. The bytes are read once, at the portal that holds them, over the private network
//! (`portal_engine::file_checks`); nothing of the picture is kept here.
//!
//! What the check says goes back with the check's own event: the portal holds a doubtful picture back until an owner or
//! admin decides. So only they change the decision, and a check that holds a picture back is not deleted.

use crate::desk::{Desk, obj, refuse};
use crate::library::is_plain_member;
use crate::util::{now_ms, text_or};
use axum::http::StatusCode;
use portal_engine::ai::IMAGE_BYTES_MAX;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::extension::{Draft, Via, WriteKind};
use portal_engine::file_checks::{file_of, holds, source};
use portal_engine::internal::{address, records_token};
use portal_engine::records::{Actor, RecordView, Records};
use portal_engine::values::is_email;
use serde_json::{Value, json};
use std::time::Duration;

pub const BINDING: &str = "*.files.created";
/// Who makes the checks; the allowance used is that of who uploaded the picture, else this one's.
const BY: &str = "uploads@ai.dashapp.cloud";
/// Portals tell about old files again when asked; only a file this new was just uploaded.
const FRESH: i64 = 24 * 3_600_000;
const PATIENCE: Duration = Duration::from_secs(20);
const AWAY: &str = "The portal that holds this picture does not answer now.";

/// Where the other portals are in the tests, with `{id}` for the portal.
#[cfg(test)]
pub static INSIDE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn is_upload(ev: &Envelope) -> bool {
    ev.source != "ai" && ev.kind.ends_with(".files.created")
}

/// The portal and the file of a check of a picture that another portal holds.
pub fn elsewhere(check: &RecordView) -> Option<(&str, &str)> {
    file_of(check.source.as_deref()?)
}

fn is_fresh(v: &Value) -> bool {
    let at = v["storedAt"].as_str().unwrap_or_default();
    let at = mongodb::bson::DateTime::parse_rfc3339_str(at);
    at.is_ok_and(|t| now_ms() - t.timestamp_millis() < FRESH)
}

pub async fn on_upload(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = &ev.data["values"];
    let id = ev.data["id"].as_str().unwrap_or_default();
    let mime = v["mime"].as_str().unwrap_or_default();
    if id.is_empty() || !mime.starts_with("image/") || !is_fresh(v) {
        return Ok(());
    }
    let desk = Desk::background(records, [&ev.org_id, BY, "", ""]);
    let settings = desk.monitoring_settings().await?;
    if settings["values"]["autoCheck"] != json!(true) {
        return Ok(());
    }
    let from = source(&ev.source, id);
    if records
        .find_by_source(&ev.org_id, "checks", &from)
        .await?
        .is_some()
    {
        return Ok(());
    }
    let place = [
        Some(ev.source.as_str()),
        v["module"].as_str(),
        v["field"].as_str(),
    ];
    let place: Vec<&str> = place.into_iter().flatten().collect();
    let by = v["uploadedBy"].as_str().filter(|e| is_email(e));
    let check = json!({
        "fileName": v["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("picture"), "url": v["url"],
        "folder": place.join(" / "), "surface": "portal", "uploadedBy": by,
    });
    let actor = Actor::person(BY);
    records
        .create(&ev.org_id, "checks", &obj(check), Some(from), &actor)
        .await?;
    Ok(())
}

/// The bytes of a picture, from the portal that holds it.
pub async fn fetch(org: &str, portal: &str, file: &str) -> ApiResult<Vec<u8>> {
    let away = || ApiError::new(StatusCode::SERVICE_UNAVAILABLE, AWAY);
    let Some(key) = key() else {
        tracing::error!("FILES_KEY is not set: pictures of other portals cannot be checked");
        return Err(away());
    };
    let trouble = |e: reqwest::Error| {
        tracing::warn!(error = %e, portal, "a portal did not give a picture to check");
        away()
    };
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(PATIENCE)
        .build()
        .map_err(trouble)?;
    let url = format!("{}/api/internal/o/{org}/files/{file}", home(portal));
    let sent = client.get(url).bearer_auth(records_token(&key, portal));
    let mut answer = sent.send().await.map_err(trouble)?;
    let status = answer.status();
    let mut bytes = Vec::new();
    while let Some(part) = answer.chunk().await.map_err(trouble)? {
        bytes.extend_from_slice(&part);
        if bytes.len() > IMAGE_BYTES_MAX {
            break;
        }
    }
    if status == StatusCode::OK {
        return Ok(bytes);
    }
    // What the portal turned down for good, in its words.
    let said: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    match (status.as_u16(), said["error"].as_str()) {
        (403 | 404 | 422, Some(why)) => Err(refuse(why)),
        _ => {
            tracing::warn!(%status, portal, "a portal did not give a picture to check");
            Err(away())
        }
    }
}

/// Only owners and admins decide about a picture, and one that is held back keeps its check: the decision lifts it.
pub async fn before_write(records: &Records, draft: &Draft) -> ApiResult<()> {
    let from = draft.current.as_ref().filter(|c| elsewhere(c).is_some());
    let Some(check) = from.filter(|_| draft.module == "checks") else {
        return Ok(());
    };
    let was = text_or(&check.values, "action");
    if draft.kind == WriteKind::Delete {
        return if holds(&was) {
            Err(refuse(
                "This check holds a picture back in another portal. Let the picture through before you delete it.",
            ))
        } else {
            Ok(())
        };
    }
    if draft.text("action") != was
        && matches!(draft.via, Via::Api | Via::Workflow)
        && is_plain_member(records, &draft.org, &draft.actor).await?
    {
        return Err(ApiError::forbidden(
            "Only an owner or admin decides about a picture.",
        ));
    }
    Ok(())
}

fn key() -> Option<String> {
    #[cfg(test)]
    return Some(portal_engine::file_checks::TEST_KEY.into());
    #[cfg(not(test))]
    std::env::var("FILES_KEY").ok().filter(|k| k.len() >= 24)
}

fn home(portal: &str) -> String {
    #[cfg(test)]
    if let Some(pattern) = INSIDE.lock().ok().and_then(|p| p.clone()) {
        return pattern.replace("{id}", portal);
    }
    address(portal)
}
