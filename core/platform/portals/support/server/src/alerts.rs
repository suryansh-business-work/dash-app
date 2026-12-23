//! Alert rules: the checks on where they send, a test message, and how the last message of each went, so a wrong
//! channel name is seen before the alert that matters.

use crate::SYSTEM;
use crate::routes::{self, live, person, queue, view};
use crate::rules::text;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Bson, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::http::AppState;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::is_email;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

/// CRM sends whoever answered an open survey a copy of it: the sign that there is a new answer.
pub const SURVEY: &str = "crm.survey-mails.created";

/// Tells the rules about a survey that was answered. The answers stay in CRM.
pub async fn survey(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = &ev.data["values"];
    if v["kind"] != "copy" {
        return Ok(());
    }
    let said = |k: &str| v[k].as_str().unwrap_or_default();
    let detail = format!(
        "By {}. Read it in CRM, under Survey results.",
        said("email")
    );
    let org = &ev.org_id;
    routes::alert(
        records,
        org,
        "survey-answered",
        said("survey"),
        &detail,
        ("", ""),
        SYSTEM,
    )
    .await
}

/// Admin tells that an application became a partner.
pub const PARTNER: &str = "admin.partner-joined.created";
/// What the other alerts hear: every booking, what was decided after a meeting, a new application, a new partner.
/// Admin tells that an application was sent.
pub const APPLICATION: &str = "admin.partner-applications.created";
pub const NEWS: [&str; 4] = [
    "bookings.bookings.*",
    "bookings.outcomes.*",
    PARTNER,
    APPLICATION,
];

/// Tells the rules of a booking that was made or cancelled, a result written after a meeting, or a new partner.
/// Other changes of a booking say nothing.
pub async fn news(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = &ev.data["values"];
    let said = |k: &str| v[k].as_str().unwrap_or_default().trim();
    let status = said("status");
    let cancelled = ev.data["changed"]
        .as_array()
        .is_some_and(|a| a.iter().any(|c| c == "status"));
    let (event, title, detail) = match ev.kind.as_str() {
        "bookings.bookings.created" => (
            "booking-made",
            said("what"),
            format!(
                "Booking {} for {}, {} people, at {}.",
                said("number"),
                said("name"),
                v["guests"],
                said("startsAt")
            ),
        ),
        "bookings.bookings.updated" if cancelled && status == "cancelled" => (
            "booking-cancelled",
            said("what"),
            format!(
                "Booking {} of {} was cancelled.",
                said("number"),
                said("name")
            ),
        ),
        "bookings.outcomes.created" | "bookings.outcomes.updated" => (
            "booking-result",
            said("what"),
            format!(
                "{} met us: {}. Decided by {}.",
                said("name"),
                said("result"),
                said("decidedBy")
            ),
        ),
        PARTNER => (
            "partner-joined",
            said("name"),
            format!(
                "Contact: {}. Read it in Admin, under Partner onboarding.",
                said("contactName")
            ),
        ),
        APPLICATION => (
            "application-sent",
            said("name"),
            format!(
                "Contact: {}, for {}. Read it in Admin, under Partner onboarding.",
                said("contactName"),
                said("kind")
            ),
        ),
        _ => return Ok(()),
    };
    routes::alert(records, &ev.org_id, event, title, &detail, ("", ""), SYSTEM).await
}

/// What is wrong with the place a rule sends to.
pub fn check_destination(channel: &str, to: &str) -> Option<&'static str> {
    static SLACK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(#?[a-z0-9][a-z0-9_-]{0,79}|[CG][A-Z0-9]{8,})$").expect("regex")
    });
    let to = to.trim();
    match channel {
        "slack" if !SLACK.is_match(to) => {
            Some("Enter a Slack channel, like #support, in lower case and without spaces")
        }
        "email" if !is_email(to) => Some("Enter a valid email"),
        "whatsapp" | "sms" if to.chars().filter(char::is_ascii_digit).count() < 8 => {
            Some("Enter a phone number with its country code")
        }
        _ => None,
    }
}

/// Sends a rule's test message: the message as it was queued.
pub async fn test(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<RecordView> {
    let rule = live(records, org, "alert-rules", id).await?;
    let v = &rule.values;
    let name = text(v, "name").unwrap_or_default();
    let message = json!({
        "subject": format!("Test alert: {name}"), "kind": "alert",
        "channel": text(v, "channel").unwrap_or_else(|| "slack".into()),
        "to": text(v, "destination").unwrap_or_default(),
        "body": format!("This is a test of the alert rule \"{name}\". Real alerts will arrive here too."),
    });
    queue(records, org, message, by).await
}

/// How the last alert to each rule's destination went.
pub async fn results(records: &Records, org: &str) -> ApiResult<Value> {
    let mut items = Map::new();
    for rule in records.all(org, "alert-rules", &Map::new()).await? {
        let v = &rule.values;
        let last = records
            .coll("outbox")
            .find_one(doc! {
                "orgId": org, "deletedAt": Bson::Null, "values.kind": "alert",
                "values.channel": text(v, "channel").unwrap_or_else(|| "slack".into()),
                "values.to": text(v, "destination").unwrap_or_default(),
            })
            .sort(doc! { "createdAt": -1 })
            .await?;
        if let Some(d) = last {
            let sent = RecordView::from_doc(&d);
            items.insert(
                rule.id,
                json!({ "status": text(&sent.values, "status"), "error": text(&sent.values, "error"), "at": sent.created_at }),
            );
        }
    }
    Ok(json!({ "items": items }))
}

async fn test_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let sent = test(&state.records, &org, &id, &email).await?;
    Ok((StatusCode::CREATED, Json(json!({ "message": view(&sent) }))))
}

async fn results_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    person(&state, &headers, &org).await?;
    Ok(Json(results(&state.records, &org).await?))
}

/// The channels of the Slack workspace, for choosing where a rule goes. The workspace is for owners and admins to read.
pub async fn slack_channels(
    records: &Records,
    org: &str,
    manager: bool,
    by: &str,
) -> ApiResult<Value> {
    if !manager {
        return Err(ApiError::forbidden(
            "Only owners and admins can read the Slack workspace.",
        ));
    }
    crate::slack::channels(records, org, by).await
}

async fn channels_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (email, manager) = person(&state, &headers, &org).await?;
    Ok(Json(
        slack_channels(&state.records, &org, manager, &email).await?,
    ))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/support/alert-rules/channels", get(channels_route))
        .route("/o/{org}/support/alert-rules/results", get(results_route))
        .route("/o/{org}/support/alert-rules/{id}/test", post(test_route))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destinations_fit_their_channel() {
        for (channel, to) in [
            ("slack", "#support"),
            ("slack", "support-alerts"),
            ("slack", "C0123456789"),
            ("email", "ops@acme.com"),
            ("sms", "+91 98000 12345"),
            ("other", ""),
        ] {
            assert_eq!(check_destination(channel, to), None, "{channel} {to}");
        }
        for (channel, to) in [
            ("slack", "#Support Team"),
            ("slack", "ops@acme.com"),
            ("email", "#support"),
            ("whatsapp", "12345"),
            ("sms", ""),
        ] {
            assert!(check_destination(channel, to).is_some(), "{channel} {to}");
        }
    }
}
