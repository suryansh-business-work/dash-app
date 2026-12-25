//! Escalating a ticket: one priority up with the times that go with it, one more on its level, the reason as an internal
//! note, and whoever has the ticket hears of it. A person does it with a reason; a ticket past a promised time is
//! escalated once by itself (`overdue.rs`).

use crate::SYSTEM;
use crate::routes::{
    address, field_error, live, new_dues, number_of, obj, person, queue, refuse, save,
    ticket_answer,
};
use crate::rules::{self, iso, now_ms, number, text};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::live::Audience;
use portal_engine::records::{RecordView, Records};
use portal_engine::writes::create;
use serde::Deserialize;
use serde_json::{Value, json};

/// The priority above `now`; the highest stays.
fn above(now: &str) -> &'static str {
    let at = rules::PRIORITIES.iter().position(|p| *p == now);
    let next = at.map_or(2, |i| i + 1);
    rules::PRIORITIES[next.min(rules::PRIORITIES.len() - 1)]
}

/// Escalates `ticket` for `reason`. `alone`: it did so by itself, which happens once.
pub async fn escalate(
    records: &Records,
    org: &str,
    ticket: &RecordView,
    reason: &str,
    by: &str,
    alone: bool,
) -> ApiResult<RecordView> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(field_error("reason", "Say why"));
    }
    if reason.chars().count() > 500 {
        return Err(field_error("reason", "Use at most 500 characters"));
    }
    let word = |key: &str| text(&ticket.values, key).unwrap_or_default();
    if rules::is_done(&word("status")) {
        return Err(refuse("This ticket is finished. Reopen it first."));
    }
    let before = word("priority");
    let priority = above(&before);
    let level = number(&ticket.values, "escalation").unwrap_or(0.0) + 1.0;
    let now = iso(now_ms());
    let mut set = obj(json!({ "escalation": level, "escalatedAt": now }));
    if priority != before {
        set.insert("priority".into(), json!(priority));
        set.extend(new_dues(records, org, ticket, priority).await?);
    }
    if alone {
        set.insert("autoEscalatedAt".into(), json!(now));
    }
    let saved = save(records, org, "tickets", ticket, set, by).await?;
    let note = format!("Escalated (level {level}, priority {priority}). Reason: {reason}");
    let author = if alone { "System" } else { by };
    create(
        records,
        org,
        "ticket-replies",
        obj(json!({ "ticket": ticket.id, "author": author, "authorEmail": address(by), "role": "note", "body": note })),
        by,
    )
    .await?;
    tell(records, org, &saved, reason, by).await?;
    Ok(saved)
}

/// Tells whoever has the ticket, unless they escalated it: an email, and a message in their open Support pages.
async fn tell(
    records: &Records,
    org: &str,
    ticket: &RecordView,
    reason: &str,
    by: &str,
) -> ApiResult<()> {
    let to = match text(&ticket.values, "assignee") {
        Some(a) if !a.eq_ignore_ascii_case(by) => a,
        _ => return Ok(()),
    };
    let no = number_of(ticket);
    let subject = text(&ticket.values, "subject").unwrap_or_default();
    let who = if by == SYSTEM {
        "Support".to_owned()
    } else {
        records.staff().name_of(by).await?
    };
    let link = format!(
        "{}/o/{org}/tickets?ticket={}",
        portal_engine::config::portal_url("support"),
        ticket.id
    );
    queue(
        records,
        org,
        json!({
            "subject": format!("Ticket escalated: {subject} [{no}]"), "kind": "alert", "channel": "email",
            "to": to, "ticketNo": no, "ticket": ticket.id,
            "body": format!("{who} escalated your ticket {no} ({subject}). Reason: {reason}\n\n{link}"),
        }),
        by,
    )
    .await?;
    let news = json!({ "ticket": ticket.id, "ticketNo": no, "subject": subject, "by": who });
    records
        .live()
        .publish(org, "escalated", news, Audience::people([to.as_str()]))
        .await;
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EscalateInput {
    reason: String,
}

async fn escalate_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<EscalateInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let ticket = live(records, &org, "tickets", &id).await?;
    let saved = escalate(records, &org, &ticket, &input.reason, &email, false).await?;
    Ok(Json(ticket_answer(records, &org, saved).await?))
}

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/o/{org}/support/tickets/{id}/escalate",
        post(escalate_route),
    )
}
