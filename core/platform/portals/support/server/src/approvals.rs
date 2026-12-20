//! What an agent may not decide alone: a refund, a discount, an exception. They ask on the ticket, the request waits in
//! the approvals inbox of Admin, and the answer comes back as an event: the ticket shows it, its conversation says who
//! decided and why, and whoever works on the ticket can go on.

use crate::SYSTEM;
use crate::routes::{self, check, live, number_of, obj, person, refuse, save};
use crate::rules::text;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use mongodb::bson::{Document, oid::ObjectId};
use portal_engine::error::ApiResult;
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::AppState;
use portal_engine::mcp::schemars;
use portal_engine::records::{RecordView, Records};
use portal_engine::values::FieldErrors;
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const ANSWERED: &str = "admin.approvals.updated";
/// The kinds of request Admin knows that a ticket can need.
const KINDS: [&str; 4] = ["refund", "expense", "change", "other"];

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(crate = "portal_engine::mcp::schemars")]
pub struct AskInput {
    /// What should be allowed, in one line.
    pub what: String,
    /// Why. Whoever decides reads it.
    pub why: String,
    /// refund, expense, change or other.
    pub kind: String,
}

async fn tell(records: &Records, org: &str, what: &str, data: Value, by: &str) -> ApiResult<()> {
    if !records.events {
        return Ok(());
    }
    let kind = format!("support.approval-requests.{what}");
    let ev = Envelope::new(&kind, "support", org, by, 0, data);
    let outbox = records.db.collection::<Document>(OUTBOX);
    outbox.insert_one(ev.outbox_doc()).await?;
    records.outbox_ready.notify_one();
    Ok(())
}

fn waits(ticket: &RecordView) -> bool {
    text(&ticket.values, "approval").as_deref() == Some("pending")
}

/// Asks owners and admins for a yes about this ticket.
pub async fn ask(
    records: &Records,
    org: &str,
    id: &str,
    input: &AskInput,
    by: &str,
) -> ApiResult<RecordView> {
    let ticket = live(records, org, "tickets", id).await?;
    let (what, why) = (input.what.trim(), input.why.trim());
    let mut wrong = FieldErrors::new();
    for (key, given, max, empty) in [
        ("what", what, 160, "Say what should be allowed"),
        ("why", why, 2000, "Say why"),
    ] {
        if given.is_empty() {
            wrong.insert(key.into(), empty.into());
        } else if given.chars().count() > max {
            wrong.insert(key.into(), format!("Use at most {max} characters"));
        }
    }
    if !KINDS.contains(&input.kind.as_str()) {
        wrong.insert("kind".into(), "Choose one of the options.".into());
    }
    check(wrong)?;
    if waits(&ticket) {
        return Err(refuse("This ticket already waits for an answer."));
    }
    let reference = ObjectId::new().to_hex();
    let set = obj(json!({ "approval": "pending", "approvalFor": what, "approvalRef": reference }));
    let saved = save(records, org, "tickets", &ticket, set, by).await?;
    let v = &saved.values;
    let part = |k: &str| text(v, k).unwrap_or_default();
    let no = number_of(&saved);
    let mut details = vec![
        format!("Ticket: {no}"),
        format!("Subject: {}", part("subject")),
    ];
    if let Some(payment) = text(v, "paymentRef") {
        details.push(format!("Payment or order: {payment}"));
    }
    let data = json!({
        "ref": reference, "type": input.kind, "title": format!("{what} ({no})"), "requestedBy": by, "summary": why,
        "details": details.join("\n"), "subjectName": part("customer"), "subjectEmail": part("email"),
        "link": format!("/o/{org}/tickets?ticket={id}"),
    });
    tell(records, org, "asked", data, by).await?;
    let line = format!("Asked for a yes: {what}. Why: {why}");
    routes::system_note(records, org, id, line, by).await?;
    Ok(saved)
}

/// The ticket needs no answer any more: it is done, or the question was taken back.
pub async fn close(
    records: &Records,
    org: &str,
    ticket: RecordView,
    by: &str,
) -> ApiResult<RecordView> {
    if !waits(&ticket) {
        return Ok(ticket);
    }
    let set = obj(json!({ "approval": "withdrawn" }));
    let saved = save(records, org, "tickets", &ticket, set, by).await?;
    let data = json!({ "ref": text(&saved.values, "approvalRef") });
    tell(records, org, "closed", data, by).await?;
    let line = "The request for a yes is taken back.".to_owned();
    routes::system_note(records, org, &saved.id, line, by).await?;
    Ok(saved)
}

pub async fn take_back(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<RecordView> {
    let ticket = live(records, org, "tickets", id).await?;
    if !waits(&ticket) {
        return Err(refuse("Nothing waits for an answer here."));
    }
    close(records, org, ticket, by).await
}

/// What was decided in Admin. Answers to other portals, and second answers, change nothing.
pub async fn answered(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let source = ev.data["source"].as_str().unwrap_or_default();
    let Some(reference) = source.strip_prefix("support:") else {
        return Ok(());
    };
    let said = |k: &str| ev.data["values"][k].as_str().unwrap_or_default().trim();
    let word = match said("status") {
        "approved" => "Approved",
        "denied" => "Denied",
        "withdrawn" => "Taken back",
        _ => return Ok(()),
    };
    let mut which = Map::new();
    which.insert("approvalRef".into(), json!(reference));
    let found = records.all(&ev.org_id, "tickets", &which).await?;
    let Some(ticket) = found.into_iter().find(waits) else {
        return Ok(());
    };
    let what = text(&ticket.values, "approvalFor").unwrap_or_default();
    let set = obj(json!({ "approval": said("status") }));
    let saved = save(records, &ev.org_id, "tickets", &ticket, set, SYSTEM).await?;
    let by = match said("reviewedBy") {
        "" => "Admin",
        by => by,
    };
    let mut line = format!("{word} by {by}: {what}.");
    if !said("reviewNotes").is_empty() {
        line.push(' ');
        line.push_str(said("reviewNotes"));
    }
    routes::system_note(records, &ev.org_id, &saved.id, line, SYSTEM).await
}

async fn ask_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<AskInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = ask(&state.records, &org, &id, &input, &email).await?;
    Ok(Json(
        routes::ticket_answer(&state.records, &org, saved).await?,
    ))
}

async fn take_back_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = take_back(&state.records, &org, &id, &email).await?;
    Ok(Json(
        routes::ticket_answer(&state.records, &org, saved).await?,
    ))
}

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/o/{org}/support/tickets/{id}/approval",
        post(ask_route).delete(take_back_route),
    )
}
