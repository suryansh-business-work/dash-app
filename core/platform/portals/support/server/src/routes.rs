//! The Support API (under /api, behind the engine's write guard). Every route works on the organization's own
//! records through the engine, so events, the outbox and the audit fields are the engine's; this adds the steps a
//! plain record save cannot: numbering, response times, status moves, threads, alerts and checks.

use crate::Support;
use crate::chat_clock;
use crate::chat_desk;
use crate::hours;
use crate::mail_in::{InboundInput, receive_mail};
use crate::mail_rules;
use crate::playlists;
use crate::probe;
use crate::promises;
use crate::rich::Words;
use crate::rules::{
    self, Activity, LearningFacts, LearningInput, Settings, SettingsInput, TicketInput,
    TranscriptLine, flag, iso, now_ms, number, parse_ms, text,
};
use crate::video;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mongodb::bson::Document;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::{Envelope, OUTBOX};
use portal_engine::http::{AppState, limited};
use portal_engine::live::Audience;
use portal_engine::records::{Actor, ListQuery, Outcome, RecordView, Records};
use portal_engine::values::{FieldErrors, is_email};
pub use portal_engine::writes::{create, live, save};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;

type Values = Map<String, Value>;

pub fn router(_ext: Arc<Support>) -> Router<AppState> {
    Router::new()
        .route(
            "/o/{org}/support/settings",
            get(settings_get).put(settings_put),
        )
        .route("/o/{org}/support/tickets", post(open_ticket_route))
        .route("/o/{org}/support/tickets/{id}", get(ticket_detail))
        .route("/o/{org}/support/tickets/{id}/replies", post(ticket_reply))
        .route("/o/{org}/support/tickets/{id}/status", post(ticket_status))
        .route("/o/{org}/support/tickets/{id}/triage", post(ticket_triage))
        .route("/o/{org}/support/tickets/{id}/reopen", post(ticket_reopen))
        .route(
            "/o/{org}/support/tickets/{id}/feedback",
            post(ticket_feedback),
        )
        .route("/o/{org}/support/callbacks", post(request_callback))
        .route(
            "/o/{org}/support/callbacks/{id}/outcome",
            post(callback_outcome),
        )
        .route("/o/{org}/support/chats", post(start_chat))
        .route("/o/{org}/support/chats/{id}", get(chat_detail))
        .route("/o/{org}/support/chats/{id}/messages", post(chat_message))
        .route("/o/{org}/support/chats/{id}/claim", post(chat_claim))
        .route("/o/{org}/support/chats/{id}/close", post(chat_close))
        .route("/o/{org}/support/chats/{id}/reopen", post(chat_reopen))
        .route("/o/{org}/support/chats/{id}/read", post(chat_read))
        .route("/o/{org}/support/chats/{id}/ticket", post(chat_escalate))
        .route("/o/{org}/support/faq-submissions", post(submit_question))
        .route(
            "/o/{org}/support/faq-submissions/{id}/convert",
            post(convert_question),
        )
        .route(
            "/o/{org}/support/faq-submissions/{id}/ignore",
            post(ignore_question),
        )
        .route("/o/{org}/support/problems", post(report_problem))
        .route("/o/{org}/support/learnings", post(create_learning))
        .route(
            "/o/{org}/support/learnings/{id}",
            put(update_learning).delete(delete_learning),
        )
        .route(
            "/o/{org}/support/learnings/{id}/status",
            post(learning_status),
        )
        .route(
            "/o/{org}/support/learnings/{id}/audience",
            put(learning_placement),
        )
        .route(
            "/o/{org}/support/learnings/{id}/chapters",
            put(learning_chapters),
        )
        .route(
            "/o/{org}/support/learnings/{id}/activity",
            post(learning_activity),
        )
        .route("/o/{org}/support/insights", get(learning_insights))
        .route("/o/{org}/support/mailboxes/{id}/rule", put(save_mail_rule))
        .route("/o/{org}/support/mail/threads", get(mail_threads))
        .route("/o/{org}/support/mail/preview", post(mail_preview))
        .route("/o/{org}/support/mail/inbound", post(mail_inbound))
}

// ---------- shared steps ----------

pub fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

pub fn field_error(key: &str, message: impl Into<String>) -> ApiError {
    let mut e = FieldErrors::new();
    e.insert(key.into(), message.into());
    ApiError::invalid(e)
}

pub fn check(errors: FieldErrors) -> ApiResult<()> {
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ApiError::invalid(errors))
    }
}

pub fn obj(v: Value) -> Values {
    v.as_object().cloned().unwrap_or_default()
}

pub fn view(r: &RecordView) -> Value {
    r.json()
}

/// The signed-in person's email, and whether they manage the organization (owner, admin or platform admin).
pub async fn person(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<(String, bool)> {
    let (user, access) = state.org(headers, org).await?;
    let manager = !limited(&user, &access);
    Ok((user.email, manager))
}

async fn settings_record(records: &Records, org: &str) -> ApiResult<Option<RecordView>> {
    Ok(records
        .all(org, "settings", &Map::new())
        .await?
        .into_iter()
        .next())
}

pub async fn settings(records: &Records, org: &str) -> ApiResult<Settings> {
    let r = settings_record(records, org).await?;
    Ok(Settings::from_values(r.as_ref().map(|r| &r.values)))
}

/// Queues an outgoing message for Communications to send.
pub async fn queue(
    records: &Records,
    org: &str,
    values: Value,
    email: &str,
) -> ApiResult<RecordView> {
    let mut v = obj(values);
    v.entry("status").or_insert(json!("queued"));
    if let Some(Value::String(s)) = v.get_mut("subject") {
        *s = s.chars().take(500).collect();
    }
    let full = text(&v, "body").unwrap_or_default();
    let kept = rules::without_links(&full);
    if kept == full || text(&v, "status").as_deref() != Some("queued") {
        return create(records, org, "outbox", v, email).await;
    }
    // Only the message that leaves carries the link. The record is saved as "sending", which nobody sends, and the
    // event that hands the message to Communications is written here with the whole text.
    v.insert("body".into(), json!(kept));
    v.insert("status".into(), json!("sending"));
    let made = create(records, org, "outbox", v, email).await?;
    if records.events {
        let mut values = made.values.clone();
        values.insert("body".into(), json!(full));
        values.insert("status".into(), json!("queued"));
        let ev = Envelope::new(
            "support.outbox.created",
            "support",
            org,
            email,
            0,
            json!({ "id": made.id, "title": text(&values, "subject"), "values": values, "changed": [], "source": null }),
        );
        records
            .db
            .collection::<Document>(OUTBOX)
            .insert_one(ev.outbox_doc())
            .await?;
    }
    Ok(made)
}

/// One alert per active rule for `event`, linked to the record it is about.
pub async fn alert(
    records: &Records,
    org: &str,
    event: &str,
    title: &str,
    detail: &str,
    link: (&str, &str),
    email: &str,
) -> ApiResult<()> {
    if !rules::ALERT_EVENTS.contains(&event) {
        return Ok(());
    }
    let mut matching = Map::new();
    matching.insert("event".into(), json!(event));
    for rule in records.all(org, "alert-rules", &matching).await? {
        if flag(&rule.values, "active") == Some(false) {
            continue;
        }
        let (subject, usual) = rules::alert_message(event, title, detail);
        let body = match text(&rule.values, "message") {
            Some(words) => rules::own_words(&words, title, detail),
            None => usual,
        };
        let mut v = json!({
            "subject": subject, "kind": "alert", "event": event, "body": body,
            "channel": text(&rule.values, "channel").unwrap_or_else(|| "slack".into()),
            "to": text(&rule.values, "destination").unwrap_or_default(),
        });
        if !link.0.is_empty() {
            v[link.0] = json!(link.1);
        }
        queue(records, org, v, email).await?;
    }
    Ok(())
}

pub fn file_ids(list: &[Value]) -> Value {
    Value::Array(
        list.iter()
            .filter_map(|f| match f {
                Value::String(id) => Some(json!({ "id": id })),
                Value::Object(o) => o.get("id").map(|id| json!({ "id": id })),
                _ => None,
            })
            .collect(),
    )
}

/// Whose address goes on a record: a person's, none for a tool (`mcp@support` is nobody's address).
pub fn address(by: &str) -> Value {
    if is_email(by) { json!(by) } else { Value::Null }
}

/// How an agent's message is signed: a tool's is simply from Support.
fn signed(by: &str) -> String {
    if is_email(by) { by } else { "Support" }.to_owned()
}

pub fn label_of(status: &str) -> &str {
    match status {
        "open" => "Open",
        "waiting-on-customer" => "Waiting on customer",
        "resolved" => "Resolved",
        "closed" => "Closed",
        other => other,
    }
}

// ---------- settings ----------

async fn settings_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    let (_, manager) = person(&state, &headers, &org).await?;
    let s = settings(&state.records, &org).await?;
    let mut out = s.json();
    out["canEdit"] = json!(manager);
    Ok(Json(out))
}

async fn settings_put(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<SettingsInput>,
) -> ApiResult<Json<Value>> {
    let (email, manager) = person(&state, &headers, &org).await?;
    if !manager {
        return Err(ApiError::forbidden(
            "Only owners and admins change Support settings.",
        ));
    }
    let records = &state.records;
    let current = settings_record(records, &org).await?;
    let now = Settings::from_values(current.as_ref().map(|r| &r.values));
    let next = rules::apply_settings(&now, &input).map_err(ApiError::invalid)?;
    if next.chat_hours.zone != now.chat_hours.zone {
        hours::check_zone(records, &next.chat_hours.zone).await?;
    }
    chat_desk::check_agents(records, &org, &now.chat_agents, &next.chat_agents).await?;
    match current {
        Some(r) => save(records, &org, "settings", &r, next.values(), &email).await?,
        None => create(records, &org, "settings", next.values(), &email).await?,
    };
    let mut out = next.json();
    out["canEdit"] = json!(true);
    Ok(Json(out))
}

// ---------- tickets ----------

pub struct FirstMessage {
    pub author: String,
    pub author_email: String,
    pub role: &'static str,
    pub body: String,
    /// The same with its formatting, already cleaned; empty for plain text.
    pub html: String,
    pub attachments: Value,
}

/// Numbers a ticket, sets its response time and writes its first message. `ticket` already exists (a reaction or
/// [`open_ticket`] made it).
pub async fn start_ticket(
    records: &Records,
    org: &str,
    ticket: RecordView,
    first: Option<FirstMessage>,
    email: &str,
) -> ApiResult<RecordView> {
    let s = settings(records, org).await?;
    let opened = parse_ms(&ticket.created_at).unwrap_or_else(now_ms);
    let priority = text(&ticket.values, "priority").unwrap_or_else(|| "medium".into());
    let no = rules::ticket_no("ST", &ticket.id);
    let mut set = promises::dues(&s, &priority, opened, false);
    set.insert("ticketNo".into(), json!(no));
    set.insert("lastMessageAt".into(), json!(iso(opened)));
    if text(&ticket.values, "status").is_none() {
        set.insert("status".into(), json!("open"));
    }
    let ticket = save(records, org, "tickets", &ticket, set, email).await?;
    if let Some(m) = first
        .filter(|m| !m.body.is_empty() || m.attachments.as_array().is_some_and(|a| !a.is_empty()))
    {
        let mut v = obj(json!({
            "ticket": ticket.id, "author": m.author, "role": m.role, "body": if m.body.is_empty() { "(attachment)".to_owned() } else { m.body },
            "attachments": m.attachments,
        }));
        if !m.html.is_empty() {
            v.insert("bodyHtml".into(), json!(m.html));
        }
        if !m.author_email.is_empty() {
            v.insert("authorEmail".into(), json!(m.author_email));
        }
        create(records, org, "ticket-replies", v, email).await?;
    }
    let who = text(&ticket.values, "customer")
        .or_else(|| text(&ticket.values, "email"))
        .unwrap_or_default();
    alert(
        records,
        org,
        "ticket-created",
        &format!(
            "{no} {}",
            text(&ticket.values, "subject").unwrap_or_default()
        ),
        &who,
        ("ticket", &ticket.id),
        email,
    )
    .await?;
    Ok(ticket)
}

/// Opens a ticket from `input`, numbered and with its first message.
pub async fn open_ticket(
    records: &Records,
    org: &str,
    input: &TicketInput,
    email: &str,
) -> ApiResult<RecordView> {
    open_ticket_from(records, org, input, None, email).await
}

/// [`open_ticket`] for what came from `source` (another portal's record). It is opened once: a second call goes on
/// with the ticket the first one made.
pub async fn open_ticket_from(
    records: &Records,
    org: &str,
    input: &TicketInput,
    source: Option<String>,
    email: &str,
) -> ApiResult<RecordView> {
    let said = Words::new(&input.description, input.description_html.as_deref())
        .map_err(|m| field_error("description", m))?;
    let input = &TicketInput {
        description: said.text,
        description_html: None,
        ..input.clone()
    };
    check(rules::check_ticket(input))?;
    let mut v = obj(json!({
        "subject": input.subject.trim(),
        "category": input.category.clone().unwrap_or_else(|| "question".into()),
        "priority": input.priority.clone().unwrap_or_else(|| "medium".into()),
        "status": "open",
        "description": input.description.trim(),
        "attachments": file_ids(&input.attachments),
    }));
    for (k, val) in [
        ("customer", &input.customer),
        ("email", &input.email),
        ("phone", &input.phone),
        ("assignee", &input.assignee),
    ] {
        if !val.trim().is_empty() {
            v.insert(k.into(), json!(val.trim()));
        }
    }
    if let Some(c) = &input.channel {
        v.insert("channel".into(), json!(c));
    }
    let earlier = match &source {
        Some(s) => records.find_by_source(org, "tickets", s).await?,
        None => None,
    };
    let ticket = match earlier {
        Some(t) if text(&t.values, "ticketNo").is_some() => return Ok(t),
        Some(t) => t,
        None => {
            let by = Actor::person(email);
            records.create(org, "tickets", &v, source, &by).await?
        }
    };
    let author = if input.customer.trim().is_empty() {
        if input.email.trim().is_empty() {
            "Customer".to_owned()
        } else {
            input.email.trim().to_owned()
        }
    } else {
        input.customer.trim().to_owned()
    };
    start_ticket(
        records,
        org,
        ticket,
        Some(FirstMessage {
            author,
            author_email: input.email.trim().to_owned(),
            role: "customer",
            body: input.description.trim().to_owned(),
            html: said.html,
            attachments: file_ids(&input.attachments),
        }),
        email,
    )
    .await
}

/// Opens a ticket on a customer's behalf: the customer hears it arrived, and the colleague it was given to hears
/// it is theirs.
pub async fn open_for(
    records: &Records,
    org: &str,
    input: &TicketInput,
    email: &str,
) -> ApiResult<RecordView> {
    let assignee = input.assignee.trim();
    if !assignee.is_empty() {
        check_assignee(records, org, assignee, email).await?;
    }
    let ticket = open_ticket(records, org, input, email).await?;
    acknowledge(records, org, &ticket, email).await?;
    if !assignee.is_empty() {
        tell_assignee(records, org, &ticket, assignee, email).await?;
    }
    Ok(ticket)
}

async fn open_ticket_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<TicketInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let ticket = open_for(&state.records, &org, &input, &email).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "ticket": view(&ticket) })),
    ))
}

pub async fn replies_of(records: &Records, org: &str, ticket: &str) -> ApiResult<Vec<RecordView>> {
    let mut m = Map::new();
    m.insert("ticket".into(), json!(ticket));
    records.all(org, "ticket-replies", &m).await
}

pub async fn ticket_answer(records: &Records, org: &str, ticket: RecordView) -> ApiResult<Value> {
    let s = settings(records, org).await?;
    let mut t = vec![ticket];
    records
        .with_refs(org, records.module("tickets")?, &mut t)
        .await?;
    let ticket = t.remove(0);
    let replies = replies_of(records, org, &ticket.id).await?;
    let v = &ticket.values;
    let now = now_ms();
    let resolved = text(v, "resolvedAt").and_then(|r| parse_ms(&r));
    let status = text(v, "status").unwrap_or_default();
    let deadline = resolved
        .filter(|_| rules::is_done(&status))
        .map(|r| rules::reopen_deadline(r, s.reopen_days, s.utc_offset_minutes));
    Ok(json!({
        "ticket": view(&ticket),
        "ticketNo": text(v, "ticketNo").unwrap_or_else(|| rules::ticket_no("ST", &ticket.id)),
        "replies": replies.iter().map(view).collect::<Vec<_>>(),
        "sla": {
            "state": rules::sla_state(
                parse_ms(&ticket.created_at),
                text(v, "firstResponseDue").and_then(|d| parse_ms(&d)),
                text(v, "firstResponseAt").and_then(|d| parse_ms(&d)),
                now,
            ),
            "dueAt": text(v, "firstResponseDue"),
            "firstResponseAt": text(v, "firstResponseAt"),
            "hours": s.sla.hours(&text(v, "priority").unwrap_or_default()),
        },
        "resolve": {
            "state": promises::resolution(&ticket, now),
            "dueAt": text(v, "resolveDue"),
            "hours": s.promises.hours(&text(v, "priority").unwrap_or_default()),
        },
        "reopen": {
            "days": s.reopen_days,
            "deadline": deadline.map(iso),
            "expired": deadline.is_some_and(|d| now >= d),
        },
    }))
}

async fn ticket_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    person(&state, &headers, &org).await?;
    let ticket = live(&state.records, &org, "tickets", &id).await?;
    Ok(Json(ticket_answer(&state.records, &org, ticket).await?))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReplyInput {
    pub body: String,
    /// The message with its formatting; the body is then its plain text.
    pub body_html: Option<String>,
    pub role: Option<String>,
    pub attachments: Vec<Value>,
    /// Who wrote it, when an agent logs a customer's message.
    pub author: Option<String>,
}

/// Whether a customer's message may still open `ticket` again.
pub fn customer_may_reply(ticket: &RecordView, s: &Settings) -> ApiResult<()> {
    let status = text(&ticket.values, "status").unwrap_or_default();
    let resolved = text(&ticket.values, "resolvedAt").and_then(|r| parse_ms(&r));
    if rules::is_done(&status)
        && rules::reopen_expired(resolved, now_ms(), s.reopen_days, s.utc_offset_minutes)
    {
        return Err(refuse(rules::reopen_expired_message(s.reopen_days)));
    }
    Ok(())
}

/// Who wrote a message: the name shown, and the address when it is not the ticket's own customer's.
#[derive(Clone, Copy)]
pub struct Author<'a> {
    pub name: &'a str,
    pub email: Option<&'a str>,
}

impl<'a> From<&'a str> for Author<'a> {
    fn from(name: &'a str) -> Self {
        Self { name, email: None }
    }
}

/// Adds a message to a ticket and moves it on: an agent's reply waits on the customer (and is the first response),
/// a customer's message opens it again, an internal note changes nothing.
#[allow(clippy::too_many_arguments)]
pub async fn add_reply(
    records: &Records,
    org: &str,
    ticket: &RecordView,
    role: &str,
    author: Author<'_>,
    words: &Words,
    attachments: &[Value],
    email: &str,
) -> ApiResult<RecordView> {
    let s = settings(records, org).await?;
    let body =
        rules::check_body(&words.text, attachments.len()).map_err(|m| field_error("body", m))?;
    if role == "customer" {
        customer_may_reply(ticket, &s)?;
    }
    let mut reply = obj(json!({
        "ticket": ticket.id, "author": author.name, "role": role,
        "body": if body.is_empty() { "(attachment)".to_owned() } else { rules::without_links(&body) },
        "attachments": file_ids(attachments),
    }));
    if !words.html.is_empty() {
        reply.insert("bodyHtml".into(), json!(words.html));
    }
    if role != "customer" {
        reply.insert("authorEmail".into(), address(email));
    } else if let Some(e) = author
        .email
        .map(str::to_owned)
        .or_else(|| text(&ticket.values, "email"))
    {
        reply.insert("authorEmail".into(), json!(e));
    }
    create(records, org, "ticket-replies", reply, email).await?;
    let now = iso(now_ms());
    let status = text(&ticket.values, "status").unwrap_or_else(|| "open".into());
    let mut set = Map::new();
    match role {
        "agent" => {
            set.insert("status".into(), json!(rules::after_agent_reply(&status)));
            set.insert("lastMessageAt".into(), json!(now));
            if text(&ticket.values, "firstResponseAt").is_none() {
                set.insert("firstResponseAt".into(), json!(now));
            }
            if text(&ticket.values, "assignee").is_none() {
                set.insert("assignee".into(), address(email));
            }
        }
        "customer" => {
            let next = rules::after_customer_reply(&status);
            set.insert("status".into(), json!(next));
            set.insert("lastMessageAt".into(), json!(now));
            if rules::is_done(&status) && !rules::is_done(next) {
                set.insert("resolvedAt".into(), Value::Null);
            }
        }
        _ => {}
    }
    let saved = if set.is_empty() {
        ticket.clone()
    } else {
        save(records, org, "tickets", ticket, set, email).await?
    };
    if role == "agent" {
        tell_reply(records, org, &saved, &body, attachments.len(), email).await?;
    }
    Ok(saved)
}

/// Sends an agent's reply on to the customer.
async fn tell_reply(
    records: &Records,
    org: &str,
    ticket: &RecordView,
    body: &str,
    files: usize,
    email: &str,
) -> ApiResult<()> {
    let no = number_of(ticket);
    let subject = text(&ticket.values, "subject").unwrap_or_default();
    let by_email = text(&ticket.values, "channel").as_deref() == Some("email");
    let mut body = body.to_owned();
    if files > 0 {
        if !body.is_empty() {
            body.push_str("\n\n");
        }
        body.push_str(&rules::files_line(files));
    }
    if let Some(line) = crate::my_tickets::page_line(records, org, ticket, email).await? {
        body.push_str(&line);
    }
    let message = |channel: &str, to: String| {
        json!({
            "subject": format!("Re: {subject} [{no}]"),
            "kind": if by_email { "agent-reply" } else { "update" },
            "channel": channel, "to": to, "ticketNo": no, "ticket": ticket.id,
            "body": if by_email && channel == "email" { body.clone() } else { format!("There is a new reply on your ticket {no}:\n\n{body}") },
        })
    };
    if let Some(to) = text(&ticket.values, "email") {
        queue(records, org, message("email", to), email).await?;
    }
    tell_phone(records, org, ticket, &message, email).await
}

/// Adds a message to ticket `id` as the page or a tool asks for it.
pub async fn reply_to(
    records: &Records,
    org: &str,
    id: &str,
    input: &ReplyInput,
    email: &str,
) -> ApiResult<RecordView> {
    let ticket = live(records, org, "tickets", id).await?;
    let words =
        Words::new(&input.body, input.body_html.as_deref()).map_err(|m| field_error("body", m))?;
    let role = match input.role.as_deref().unwrap_or("agent") {
        "agent" => "agent",
        "note" => "note",
        "customer" => "customer",
        _ => return Err(field_error("role", "Choose agent, note or customer")),
    };
    let author = if role == "customer" {
        input
            .author
            .clone()
            .filter(|a| !a.trim().is_empty())
            .or_else(|| text(&ticket.values, "customer"))
            .or_else(|| text(&ticket.values, "email"))
            .unwrap_or_else(|| "Customer".into())
    } else {
        signed(email)
    };
    add_reply(
        records,
        org,
        &ticket,
        role,
        author.as_str().into(),
        &words,
        &input.attachments,
        email,
    )
    .await
}

async fn ticket_reply(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ReplyInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = reply_to(&state.records, &org, &id, &input, &email).await?;
    Ok(Json(ticket_answer(&state.records, &org, saved).await?))
}

pub async fn system_note(
    records: &Records,
    org: &str,
    ticket: &str,
    body: String,
    email: &str,
) -> ApiResult<()> {
    create(
        records,
        org,
        "ticket-replies",
        obj(json!({ "ticket": ticket, "author": "System", "role": "system", "body": body })),
        email,
    )
    .await?;
    Ok(())
}

/// A message to a ticket's customer did not go out: says so in the conversation, once, so an agent can call instead.
pub async fn note_not_sent(
    records: &Records,
    org: &str,
    outbox: &str,
    why: &str,
    by: &str,
) -> ApiResult<()> {
    let Some(sent) = records.get(org, "outbox", outbox).await? else {
        return Ok(());
    };
    let v = &sent.values;
    let kind = text(v, "kind").unwrap_or_default();
    let Some(ticket) =
        text(v, "ticket").filter(|_| matches!(kind.as_str(), "agent-reply" | "update"))
    else {
        return Ok(());
    };
    if live(records, org, "tickets", &ticket).await.is_err() {
        return Ok(());
    }
    let line = format!(
        "The {} to {} could not be sent: {why}",
        if text(v, "channel").as_deref() == Some("whatsapp") {
            "WhatsApp message"
        } else {
            "email"
        },
        text(v, "to").unwrap_or_default(),
    );
    let last = replies_of(records, org, &ticket).await?;
    if last
        .iter()
        .any(|r| text(&r.values, "body").as_deref() == Some(&line))
    {
        return Ok(());
    }
    system_note(records, org, &ticket, line, by).await
}

#[derive(Deserialize)]
struct StatusInput {
    status: String,
}

/// The reference of a ticket.
pub fn number_of(ticket: &RecordView) -> String {
    text(&ticket.values, "ticketNo").unwrap_or_else(|| rules::ticket_no("ST", &ticket.id))
}

/// Queues an update for the ticket's customer: an email when there is an address, and a WhatsApp message when
/// Settings turned those on and there is a phone number.
pub async fn tell_customer(
    records: &Records,
    org: &str,
    ticket: &RecordView,
    what: &str,
    body: &str,
    email: &str,
) -> ApiResult<()> {
    let v = &ticket.values;
    let no = number_of(ticket);
    let subject = format!("{what}: {} [{no}]", text(v, "subject").unwrap_or_default());
    let page = crate::my_tickets::page_line(records, org, ticket, email).await?;
    let body = format!("{body}{}", page.unwrap_or_default());
    let message = |channel: &str, to: String| {
        json!({ "subject": subject, "kind": "update", "channel": channel, "to": to, "body": body,
                "ticketNo": no, "ticket": ticket.id })
    };
    if let Some(to) = text(v, "email") {
        queue(records, org, message("email", to), email).await?;
    }
    tell_phone(records, org, ticket, &message, email).await
}

/// The WhatsApp half of [`tell_customer`].
async fn tell_phone(
    records: &Records,
    org: &str,
    ticket: &RecordView,
    message: &(dyn Fn(&str, String) -> Value + Sync),
    email: &str,
) -> ApiResult<()> {
    if let Some(to) = text(&ticket.values, "phone")
        && settings(records, org).await?.customer_whatsapp
    {
        queue(records, org, message("whatsapp", to), email).await?;
    }
    Ok(())
}

/// Tells the customer their request arrived and how to refer to it.
pub async fn acknowledge(
    records: &Records,
    org: &str,
    ticket: &RecordView,
    email: &str,
) -> ApiResult<()> {
    let no = number_of(ticket);
    let body = format!(
        "We received your request \"{}\". Your ticket number is {no}. We will get back to you soon.",
        text(&ticket.values, "subject").unwrap_or_default()
    );
    tell_customer(
        records,
        org,
        ticket,
        "We received your request",
        &body,
        email,
    )
    .await
}

/// Moves a ticket to `status`, with a line in the conversation and, when it is resolved or closed, an update to the
/// customer (the closed one asks for a rating).
pub async fn set_status(
    records: &Records,
    org: &str,
    id: &str,
    status: &str,
    email: &str,
) -> ApiResult<RecordView> {
    let ticket = live(records, org, "tickets", id).await?;
    if !rules::TICKET_STATUSES.contains(&status) {
        return Err(field_error("status", "Choose one of the options."));
    }
    if text(&ticket.values, "status").as_deref() == Some(status) {
        return Ok(ticket);
    }
    let mut set = Map::new();
    set.insert("status".into(), json!(status));
    set.insert(
        "resolvedAt".into(),
        if rules::is_done(status) {
            json!(iso(now_ms()))
        } else {
            Value::Null
        },
    );
    let saved = save(records, org, "tickets", &ticket, set, email).await?;
    system_note(
        records,
        org,
        id,
        format!("Status changed to {} by {email}.", label_of(status)),
        email,
    )
    .await?;
    let saved = if rules::is_done(status) {
        crate::approvals::close(records, org, saved, email).await?
    } else {
        saved
    };
    let no = number_of(&saved);
    let subject = text(&saved.values, "subject").unwrap_or_default();
    match status {
        "resolved" => {
            let body = format!(
                "Your ticket {no} ({subject}) is resolved. If something is still wrong, reply and we will pick it up again."
            );
            tell_customer(records, org, &saved, "Resolved", &body, email).await?;
        }
        "closed" if number(&saved.values, "rating").is_none() => {
            let ask = if text(&saved.values, "email").is_some()
                || text(&saved.values, "phone").is_some()
            {
                let link = crate::rating::link(records, org, &saved, email).await?;
                format!(" How did we do? Rate us from 1 to 5: {link}")
            } else {
                String::new()
            };
            let body = format!("Your ticket {no} ({subject}) is closed.{ask}");
            tell_customer(records, org, &saved, "How did we do", &body, email).await?;
        }
        "closed" => {
            let body = format!("Your ticket {no} ({subject}) is closed.");
            tell_customer(records, org, &saved, "Closed", &body, email).await?;
        }
        _ => {}
    }
    Ok(saved)
}

async fn ticket_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<StatusInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = set_status(&state.records, &org, &id, &input.status, &email).await?;
    Ok(Json(ticket_answer(&state.records, &org, saved).await?))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TriageInput {
    pub priority: Option<String>,
    pub category: Option<String>,
    /// An email, or "" to unassign.
    pub assignee: Option<String>,
}

/// `assignee` may hold a ticket: a colleague who can open Support, or the person assigning it to themselves.
pub async fn check_assignee(
    records: &Records,
    org: &str,
    assignee: &str,
    by: &str,
) -> ApiResult<()> {
    if !is_email(assignee) {
        return Err(field_error("assignee", "Enter a valid email"));
    }
    if !assignee.eq_ignore_ascii_case(by) && !records.staff().is_staff(org, assignee).await? {
        return Err(field_error(
            "assignee",
            "Pick a colleague who can open Support",
        ));
    }
    Ok(())
}

/// Tells `assignee` a ticket is theirs now: an email, and a message in their open Support pages. Nothing when they
/// took it themselves.
pub async fn tell_assignee(
    records: &Records,
    org: &str,
    ticket: &RecordView,
    assignee: &str,
    by: &str,
) -> ApiResult<()> {
    if assignee.eq_ignore_ascii_case(by) {
        return Ok(());
    }
    let no = number_of(ticket);
    let subject = text(&ticket.values, "subject").unwrap_or_default();
    let who = if by == crate::SYSTEM {
        "A mail rule".to_owned()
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
            "subject": format!("Ticket assigned to you: {subject} [{no}]"), "kind": "alert", "channel": "email",
            "to": assignee, "ticketNo": no, "ticket": ticket.id,
            "body": format!("{who} assigned ticket {no} ({subject}) to you.\n\n{link}"),
        }),
        by,
    )
    .await?;
    records
        .live()
        .publish(
            org,
            "assigned",
            json!({ "ticket": ticket.id, "ticketNo": no, "subject": subject, "by": who }),
            Audience::people([assignee]),
        )
        .await;
    Ok(())
}

/// The times a new priority sets: to resolve while the ticket is not done, and to answer while nobody has yet.
pub async fn new_dues(
    records: &Records,
    org: &str,
    ticket: &RecordView,
    priority: &str,
) -> ApiResult<Values> {
    if rules::is_done(&text(&ticket.values, "status").unwrap_or_default()) {
        return Ok(Map::new());
    }
    let s = settings(records, org).await?;
    let opened = parse_ms(&ticket.created_at).unwrap_or_else(now_ms);
    let replied = text(&ticket.values, "firstResponseAt").is_some();
    Ok(promises::dues(&s, priority, opened, replied))
}

/// Changes a ticket's priority, category or assignee. A new assignee is told, and the conversation says who it is.
pub async fn triage(
    records: &Records,
    org: &str,
    id: &str,
    input: &TriageInput,
    email: &str,
) -> ApiResult<RecordView> {
    let ticket = live(records, org, "tickets", id).await?;
    let mut set = Map::new();
    if let Some(p) = &input.priority {
        if !rules::PRIORITIES.contains(&p.as_str()) {
            return Err(field_error("priority", "Choose one of the options."));
        }
        set.insert("priority".into(), json!(p));
        set.extend(new_dues(records, org, &ticket, p).await?);
    }
    if let Some(c) = &input.category {
        set.insert("category".into(), json!(c));
    }
    let before = text(&ticket.values, "assignee").unwrap_or_default();
    let mut next = None;
    if let Some(a) = input.assignee.as_deref().map(str::trim) {
        if a.is_empty() {
            set.insert("assignee".into(), Value::Null);
        } else {
            // The one who has it keeps it, even after leaving the team.
            if !a.eq_ignore_ascii_case(&before) {
                check_assignee(records, org, a, email).await?;
            }
            set.insert("assignee".into(), json!(a));
        }
        if !a.eq_ignore_ascii_case(&before) {
            next = Some(a.to_owned());
        }
    }
    let saved = save(records, org, "tickets", &ticket, set, email).await?;
    if let Some(a) = next {
        let line = if a.is_empty() {
            format!("Unassigned by {email}.")
        } else {
            format!("Assigned to {a} by {email}.")
        };
        system_note(records, org, id, line, email).await?;
        if !a.is_empty() {
            tell_assignee(records, org, &saved, &a, email).await?;
        }
    }
    Ok(saved)
}

async fn ticket_triage(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<TriageInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = triage(&state.records, &org, &id, &input, &email).await?;
    Ok(Json(ticket_answer(&state.records, &org, saved).await?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ReasonInput {
    reason: String,
}

/// Opens a ticket again, with the reason in the conversation.
pub async fn reopen(
    records: &Records,
    org: &str,
    id: &str,
    reason: &str,
    email: &str,
) -> ApiResult<RecordView> {
    let ticket = live(records, org, "tickets", id).await?;
    let reason = reason.trim();
    if reason.chars().count() > 500 {
        return Err(field_error("reason", "Use at most 500 characters"));
    }
    let body = if reason.is_empty() {
        "Re-opened this ticket.".to_owned()
    } else {
        format!("Re-opened this ticket. Reason: {reason}")
    };
    create(
        records,
        org,
        "ticket-replies",
        obj(json!({ "ticket": id, "author": signed(email), "authorEmail": address(email), "role": "agent", "body": body })),
        email,
    )
    .await?;
    let count = number(&ticket.values, "reopenCount").unwrap_or(0.0) + 1.0;
    let saved = save(
        records,
        org,
        "tickets",
        &ticket,
        obj(json!({ "status": "open", "resolvedAt": null, "lastMessageAt": iso(now_ms()), "reopenCount": count })),
        email,
    )
    .await?;
    let no = number_of(&ticket);
    alert(
        records,
        org,
        "ticket-reopened",
        &format!(
            "{no} {}",
            text(&ticket.values, "subject").unwrap_or_default()
        ),
        reason,
        ("ticket", &ticket.id),
        email,
    )
    .await?;
    Ok(saved)
}

async fn ticket_reopen(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ReasonInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = reopen(&state.records, &org, &id, &input.reason, &email).await?;
    Ok(Json(ticket_answer(&state.records, &org, saved).await?))
}

#[derive(Deserialize)]
struct FeedbackInput {
    rating: f64,
    #[serde(default)]
    comment: String,
}

/// Keeps the customer's rating, once; 2 or less raises the low-rating alert.
pub async fn rate(
    records: &Records,
    org: &str,
    id: &str,
    rating: f64,
    comment: &str,
    email: &str,
) -> ApiResult<RecordView> {
    let ticket = live(records, org, "tickets", id).await?;
    let rating = rules::check_feedback(
        &text(&ticket.values, "status").unwrap_or_default(),
        number(&ticket.values, "rating"),
        rating,
    )
    .map_err(|m| field_error("rating", m))?;
    let comment: String = comment.trim().chars().take(1000).collect();
    let saved = save(
        records,
        org,
        "tickets",
        &ticket,
        obj(json!({ "rating": rating, "feedback": comment })),
        email,
    )
    .await?;
    if rating <= 2 {
        let no = number_of(&ticket);
        alert(
            records,
            org,
            "low-rating",
            &format!("{no} rated {rating}/5"),
            &comment,
            ("ticket", &ticket.id),
            email,
        )
        .await?;
    }
    Ok(saved)
}

async fn ticket_feedback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<FeedbackInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = rate(
        &state.records,
        &org,
        &id,
        input.rating,
        &input.comment,
        &email,
    )
    .await?;
    Ok(Json(ticket_answer(&state.records, &org, saved).await?))
}

// ---------- callbacks ----------

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CallbackInput {
    pub name: String,
    pub phone: String,
    pub email: String,
    pub reason: String,
    pub preferred_time: Option<String>,
    pub ticket: Option<String>,
}

/// Takes a callback request, numbered and with its alert. `by_customer`: the customer typed it themselves, so
/// Settings may have AI read the reason first.
pub async fn new_callback(
    records: &Records,
    org: &str,
    input: CallbackInput,
    by_customer: bool,
    email: &str,
) -> ApiResult<RecordView> {
    let mut e = FieldErrors::new();
    if input.name.trim().is_empty() {
        e.insert("name".into(), "Enter the customer's name".into());
    }
    if input.phone.trim().is_empty() {
        e.insert("phone".into(), "No phone number to call".into());
    }
    if input.reason.trim().chars().count() > 500 {
        e.insert("reason".into(), "Use at most 500 characters".into());
    }
    check(e)?;
    if by_customer && settings(records, org).await?.callback_ai_check {
        // An AI that is off or does not answer never keeps a customer from asking.
        if let Ok(c) = crate::ask::check_reason(records, org, &input.reason, email).await
            && !c.clear
        {
            return Err(field_error("reason", c.message));
        }
    }
    let mut v = obj(
        json!({ "name": input.name.trim(), "phone": input.phone.trim(), "reason": input.reason.trim(), "status": "pending" }),
    );
    if !input.email.trim().is_empty() {
        v.insert("email".into(), json!(input.email.trim()));
    }
    if let Some(t) = input.preferred_time.filter(|t| !t.trim().is_empty()) {
        v.insert("preferredTime".into(), json!(t));
    }
    if let Some(t) = input.ticket.filter(|t| !t.trim().is_empty()) {
        v.insert("ticket".into(), json!(t));
    }
    let made = create(records, org, "callbacks", v, email).await?;
    let no = rules::ticket_no("CB", &made.id);
    let made = save(
        records,
        org,
        "callbacks",
        &made,
        obj(json!({ "requestNo": no })),
        email,
    )
    .await?;
    alert(
        records,
        org,
        "callback-requested",
        &format!("{no} {}", input.name.trim()),
        &format!("{} {}", input.phone.trim(), input.reason.trim()),
        ("", ""),
        email,
    )
    .await?;
    Ok(made)
}

async fn request_callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<CallbackInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let made = new_callback(&state.records, &org, input, false, &email).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "callback": view(&made) })),
    ))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeInput {
    pub action: String,
    pub duration_minutes: Option<f64>,
    pub conclusion: Option<String>,
}

/// Records the call made for a callback request.
pub async fn record_call(
    records: &Records,
    org: &str,
    id: &str,
    input: OutcomeInput,
    email: &str,
) -> ApiResult<RecordView> {
    let cb = live(records, org, "callbacks", id).await?;
    let status = text(&cb.values, "status").unwrap_or_else(|| "pending".into());
    let next = rules::callback_after(&status, &input.action).map_err(refuse)?;
    let mut set = Map::new();
    set.insert("status".into(), json!(next));
    if next == "contacted" || text(&cb.values, "contactedAt").is_none() {
        set.insert("contactedBy".into(), address(email));
        set.insert("contactedAt".into(), json!(iso(now_ms())));
    }
    if let Some(secs) = rules::duration_seconds(input.duration_minutes) {
        set.insert("durationSeconds".into(), json!(secs));
    }
    if let Some(c) = input.conclusion {
        let c = c.trim();
        if c.chars().count() > 1000 {
            return Err(field_error("conclusion", "Use at most 1000 characters"));
        }
        if !c.is_empty() {
            set.insert("conclusion".into(), json!(c));
        }
    }
    save(records, org, "callbacks", &cb, set, email).await
}

async fn callback_outcome(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<OutcomeInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = record_call(&state.records, &org, &id, input, &email).await?;
    Ok(Json(json!({ "callback": view(&saved) })))
}

// ---------- chats ----------

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatInput {
    pub visitor: String,
    pub email: String,
    pub phone: String,
    pub message: String,
    pub page_url: String,
}

pub async fn messages_of(records: &Records, org: &str, chat: &str) -> ApiResult<Vec<RecordView>> {
    let mut m = Map::new();
    m.insert("chat".into(), json!(chat));
    records.all(org, "chat-messages", &m).await
}

pub async fn chat_answer(records: &Records, org: &str, chat: RecordView) -> ApiResult<Value> {
    let mut c = vec![chat];
    records
        .with_refs(org, records.module("chats")?, &mut c)
        .await?;
    let chat = c.remove(0);
    let messages = messages_of(records, org, &chat.id).await?;
    let presence = crate::visitor_chat::presence(records, org, &chat.id).await?;
    let closes = match presence {
        Value::Null => None,
        _ => chat_clock::closes_at(&chat, &settings(records, org).await?),
    };
    Ok(
        json!({ "closesAt": closes, "chat": view(&chat), "messages": messages.iter().map(view).collect::<Vec<_>>(), "presence": presence }),
    )
}

#[allow(clippy::too_many_arguments)]
pub async fn post_message(
    records: &Records,
    org: &str,
    chat: &str,
    author: &str,
    role: &str,
    body: &str,
    attachments: &[Value],
    email: &str,
) -> ApiResult<()> {
    let mut v = obj(
        json!({ "chat": chat, "author": author, "role": role, "body": body, "attachments": file_ids(attachments) }),
    );
    if role == "agent" {
        v.insert("authorEmail".into(), address(email));
    }
    create(records, org, "chat-messages", v, email).await?;
    Ok(())
}

/// Starts a chat with the visitor's first message. `with_ai`: the assistant answers first, so the team is alerted only
/// when it hands the chat over.
pub async fn open_chat(
    records: &Records,
    org: &str,
    input: &ChatInput,
    with_ai: bool,
    email: &str,
) -> ApiResult<RecordView> {
    let mut e = FieldErrors::new();
    if input.visitor.trim().is_empty() {
        e.insert("visitor".into(), "Enter the visitor's name".into());
    }
    if input.message.trim().is_empty() {
        e.insert(
            "message".into(),
            "Message text or attachment required".into(),
        );
    }
    check(e)?;
    let now = iso(now_ms());
    let mut v = obj(json!({
        "visitor": input.visitor.trim(), "status": "waiting", "lastMessageAt": now,
        "lastMessage": rules::preview_of(&input.message), "unread": 1, "withAi": with_ai,
    }));
    for (k, val) in [
        ("email", &input.email),
        ("phone", &input.phone),
        ("pageUrl", &input.page_url),
    ] {
        if !val.trim().is_empty() {
            v.insert(k.into(), json!(val.trim()));
        }
    }
    let chat = create(records, org, "chats", v, email).await?;
    let no = rules::ticket_no("CH", &chat.id);
    let chat = save(
        records,
        org,
        "chats",
        &chat,
        obj(json!({ "chatNo": no })),
        email,
    )
    .await?;
    post_message(
        records,
        org,
        &chat.id,
        input.visitor.trim(),
        "visitor",
        input.message.trim(),
        &[],
        email,
    )
    .await?;
    if !with_ai {
        alert(
            records,
            org,
            "chat-started",
            &format!("{no} {}", input.visitor.trim()),
            &rules::preview_of(&input.message),
            ("", ""),
            email,
        )
        .await?;
        return chat_desk::give(records, org, chat, email).await;
    }
    Ok(chat)
}

async fn start_chat(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<ChatInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let chat = open_chat(records, &org, &input, false, &email).await?;
    Ok((
        StatusCode::CREATED,
        Json(chat_answer(records, &org, chat).await?),
    ))
}

async fn chat_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    person(&state, &headers, &org).await?;
    let chat = live(&state.records, &org, "chats", &id).await?;
    Ok(Json(chat_answer(&state.records, &org, chat).await?))
}

/// Whether an agent answers the chat. One it was only given to (`chat_desk.rs`) has not picked it up yet.
pub fn picked_up(chat: &RecordView) -> bool {
    let waits = text(&chat.values, "status").as_deref() == Some("waiting");
    text(&chat.values, "agent").is_some() && !waits
}

/// Puts `email` on a chat nobody has picked up, with the notice the visitor sees.
async fn claim(
    records: &Records,
    org: &str,
    chat: RecordView,
    email: &str,
) -> ApiResult<RecordView> {
    if picked_up(&chat) || !is_email(email) {
        return Ok(chat);
    }
    let notice = rules::claim_notice(email);
    post_message(
        records,
        org,
        &chat.id,
        "System",
        "system",
        &notice,
        &[],
        email,
    )
    .await?;
    let status = if text(&chat.values, "status").as_deref() == Some("closed") {
        "closed"
    } else {
        "active"
    };
    save(
        records,
        org,
        "chats",
        &chat,
        obj(json!({ "agent": email, "status": status, "withAi": false, "lastMessageAt": iso(now_ms()), "lastMessage": notice })),
        email,
    )
    .await
}

/// Adds a message to a chat: an agent's picks it up, a visitor's opens a closed one again within the window.
pub async fn send_chat(
    records: &Records,
    org: &str,
    id: &str,
    input: &ReplyInput,
    email: &str,
) -> ApiResult<RecordView> {
    let mut chat = live(records, org, "chats", id).await?;
    let role = match input.role.as_deref().unwrap_or("agent") {
        "agent" => "agent",
        "visitor" => "visitor",
        _ => return Err(field_error("role", "Choose agent or visitor")),
    };
    let body = rules::check_body(&input.body, input.attachments.len())
        .map_err(|_| field_error("body", "Message text or attachment required"))?;
    if rules::without_links(&body) != body {
        return Err(field_error(
            "body",
            "Send a personal link by email: the whole team can read the chat",
        ));
    }
    let status = text(&chat.values, "status").unwrap_or_else(|| "waiting".into());
    let mut set = Map::new();
    if role == "agent" {
        chat = claim(records, org, chat, email).await?;
        post_message(
            records,
            org,
            id,
            &signed(email),
            "agent",
            &body,
            &input.attachments,
            email,
        )
        .await?;
        set.insert("unread".into(), json!(0));
        set.insert("agentReadAt".into(), json!(iso(now_ms())));
        set.insert("withAi".into(), json!(false));
        if status == "waiting" {
            set.insert("status".into(), json!("active"));
        }
    } else {
        if status == "closed" {
            let s = settings(records, org).await?;
            let closed = text(&chat.values, "closedAt").and_then(|c| parse_ms(&c));
            if rules::reopen_expired(closed, now_ms(), s.reopen_days, s.utc_offset_minutes) {
                return Err(refuse(format!(
                    "This chat can no longer be reopened — the {}-day window has passed. Please start a new chat.",
                    s.reopen_days
                )));
            }
            set.insert(
                "status".into(),
                json!(if text(&chat.values, "agent").is_some() {
                    "active"
                } else {
                    "waiting"
                }),
            );
            set.insert("closedAt".into(), Value::Null);
        }
        let visitor = text(&chat.values, "visitor").unwrap_or_else(|| "Visitor".into());
        post_message(
            records,
            org,
            id,
            &visitor,
            "visitor",
            &body,
            &input.attachments,
            email,
        )
        .await?;
        set.insert(
            "unread".into(),
            json!(number(&chat.values, "unread").unwrap_or(0.0) + 1.0),
        );
    }
    set.insert("lastMessageAt".into(), json!(iso(now_ms())));
    set.insert("lastMessage".into(), json!(rules::preview_of(&body)));
    save(records, org, "chats", &chat, set, email).await
}

async fn chat_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ReplyInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let chat = send_chat(&state.records, &org, &id, &input, &email).await?;
    Ok(Json(chat_answer(&state.records, &org, chat).await?))
}

async fn chat_claim(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let chat = live(records, &org, "chats", &id).await?;
    let chat = claim(records, &org, chat, &email).await?;
    Ok(Json(chat_answer(records, &org, chat).await?))
}

/// Closes a chat, with a line saying who did.
pub async fn close_chat(
    records: &Records,
    org: &str,
    id: &str,
    email: &str,
) -> ApiResult<RecordView> {
    close_with(records, org, id, &format!("Chat closed by {email}."), email).await
}

pub async fn close_with(
    records: &Records,
    org: &str,
    id: &str,
    line: &str,
    email: &str,
) -> ApiResult<RecordView> {
    let chat = live(records, org, "chats", id).await?;
    if text(&chat.values, "status").as_deref() == Some("closed") {
        return Ok(chat);
    }
    post_message(records, org, id, "System", "system", line, &[], email).await?;
    let chat = save(
        records,
        org,
        "chats",
        &chat,
        obj(json!({ "status": "closed", "closedAt": iso(now_ms()), "unread": 0 })),
        email,
    )
    .await?;
    chat_clock::send_transcript(records, org, &chat, email).await?;
    Ok(chat)
}

async fn chat_close(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let chat = close_chat(&state.records, &org, &id, &email).await?;
    Ok(Json(chat_answer(&state.records, &org, chat).await?))
}

async fn chat_reopen(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ReasonInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let chat = live(records, &org, "chats", &id).await?;
    let reason = input.reason.trim();
    let notice = if reason.is_empty() {
        format!("Chat re-opened by {email}.")
    } else {
        format!("Chat re-opened by {email}. Reason: {reason}")
    };
    post_message(records, &org, &id, "System", "system", &notice, &[], &email).await?;
    let status = if text(&chat.values, "agent").is_some() {
        "active"
    } else {
        "waiting"
    };
    let chat = save(
        records,
        &org,
        "chats",
        &chat,
        obj(json!({ "status": status, "closedAt": null, "lastMessageAt": iso(now_ms()), "lastMessage": notice })),
        &email,
    )
    .await?;
    Ok(Json(chat_answer(records, &org, chat).await?))
}

async fn chat_read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let chat = live(records, &org, "chats", &id).await?;
    let chat = if number(&chat.values, "unread").unwrap_or(0.0) > 0.0 {
        save(
            records,
            &org,
            "chats",
            &chat,
            obj(json!({ "unread": 0, "agentReadAt": iso(now_ms()) })),
            &email,
        )
        .await?
    } else {
        chat
    };
    Ok(Json(json!({ "chat": view(&chat) })))
}

pub fn chat_lines(chat: &RecordView, messages: &[RecordView]) -> (String, Vec<TranscriptLine>) {
    let visitor = text(&chat.values, "visitor").unwrap_or_else(|| "Visitor".into());
    let lines = messages
        .iter()
        .map(|m| TranscriptLine {
            who: match text(&m.values, "role").as_deref() {
                Some("visitor") => visitor.clone(),
                Some("system") => "System".into(),
                _ => text(&m.values, "author").unwrap_or_else(|| "Support".into()),
            },
            when: m.created_at.clone(),
            body: rules::said(
                &text(&m.values, "body").unwrap_or_default(),
                rules::files_of(&m.values),
            ),
        })
        .collect();
    (visitor, lines)
}

/// Turns a chat into a ticket that starts with what was said: the chat after, and the ticket.
pub async fn escalate(
    records: &Records,
    org: &str,
    id: &str,
    email: &str,
) -> ApiResult<(RecordView, RecordView)> {
    let chat = live(records, org, "chats", id).await?;
    if let Some(t) = text(&chat.values, "ticket") {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("This chat already has a ticket ({t})."),
        ));
    }
    let messages = messages_of(records, org, id).await?;
    let (visitor, lines) = chat_lines(&chat, &messages);
    let no = text(&chat.values, "chatNo").unwrap_or_else(|| rules::ticket_no("CH", &chat.id));
    let transcript = rules::transcript_text(&format!("Chat {no}"), &[], &lines);
    let input = TicketInput {
        subject: format!("Chat {no} with {visitor}")
            .chars()
            .take(200)
            .collect(),
        customer: visitor,
        email: text(&chat.values, "email").unwrap_or_default(),
        phone: text(&chat.values, "phone").unwrap_or_default(),
        channel: Some("chat".into()),
        description: transcript.chars().take(10_000).collect(),
        assignee: text(&chat.values, "agent").unwrap_or_default(),
        ..TicketInput::default()
    };
    let ticket = open_ticket(records, org, &input, email).await?;
    acknowledge(records, org, &ticket, email).await?;
    let chat = save(
        records,
        org,
        "chats",
        &chat,
        obj(json!({ "ticket": ticket.id })),
        email,
    )
    .await?;
    Ok((chat, ticket))
}

async fn chat_escalate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let (chat, ticket) = escalate(&state.records, &org, &id, &email).await?;
    let mut answer = chat_answer(&state.records, &org, chat).await?;
    answer["ticket"] = view(&ticket);
    Ok((StatusCode::CREATED, Json(answer)))
}

// ---------- FAQ submissions ----------

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct QuestionInput {
    pub question: String,
    pub email: String,
    pub page: String,
}

/// Keeps a question someone asked, alerts the team and thanks the sender.
pub async fn ask_question(
    records: &Records,
    org: &str,
    input: &QuestionInput,
    email: &str,
) -> ApiResult<RecordView> {
    check(rules::check_question(&input.question, &input.email))?;
    let mut v = obj(json!({ "question": input.question.trim(), "status": "new" }));
    if !input.email.trim().is_empty() {
        v.insert("email".into(), json!(input.email.trim().to_lowercase()));
    }
    if !input.page.trim().is_empty() {
        let page: String = input.page.trim().chars().take(80).collect();
        v.insert("page".into(), json!(page.to_lowercase()));
    }
    let made = create(records, org, "faq-submissions", v, email).await?;
    alert(
        records,
        org,
        "faq-submitted",
        input.question.trim(),
        input.email.trim(),
        ("", ""),
        email,
    )
    .await?;
    if !input.email.trim().is_empty() {
        queue(
            records,
            org,
            json!({ "subject": "We received your question", "kind": "update", "channel": "email", "to": input.email.trim(),
                    "body": format!("{THANKS}\n\n{}", input.question.trim()) }),
            email,
        )
        .await?;
    }
    Ok(made)
}

/// What someone who asked a question reads.
pub const THANKS: &str = "Thanks! We will look into your question.";

async fn submit_question(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<QuestionInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let made = ask_question(&state.records, &org, &input, &email).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "submission": view(&made), "message": THANKS })),
    ))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FaqInput {
    pub question: String,
    pub answer: String,
    pub category: Option<String>,
    pub active: Option<bool>,
    pub sort_order: Option<f64>,
}

/// Publishes a question as an FAQ: the question after, and the FAQ.
pub async fn publish_question(
    records: &Records,
    org: &str,
    id: &str,
    input: FaqInput,
    email: &str,
) -> ApiResult<(RecordView, RecordView)> {
    let sub = live(records, org, "faq-submissions", id).await?;
    if text(&sub.values, "status").as_deref() == Some("converted") {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This question is already an FAQ.",
        ));
    }
    check(rules::check_faq(&input.question, &input.answer))?;
    let faq = create(
        records,
        org,
        "faqs",
        obj(json!({
            "question": input.question.trim(), "answer": input.answer.trim(),
            "category": input.category.unwrap_or_else(|| "general".into()),
            "active": input.active.unwrap_or(true), "sortOrder": input.sort_order.unwrap_or(0.0),
        })),
        email,
    )
    .await?;
    let sub = save(
        records,
        org,
        "faq-submissions",
        &sub,
        obj(json!({ "status": "converted", "faq": faq.id })),
        email,
    )
    .await?;
    Ok((sub, faq))
}

async fn convert_question(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<FaqInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let (sub, faq) = publish_question(&state.records, &org, &id, input, &email).await?;
    Ok(Json(json!({ "submission": view(&sub), "faq": view(&faq) })))
}

/// Sets a question aside.
pub async fn ignore(records: &Records, org: &str, id: &str, email: &str) -> ApiResult<RecordView> {
    let sub = live(records, org, "faq-submissions", id).await?;
    if text(&sub.values, "status").as_deref() == Some("converted") {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "This question is already an FAQ.",
        ));
    }
    save(
        records,
        org,
        "faq-submissions",
        &sub,
        obj(json!({ "status": "ignored" })),
        email,
    )
    .await
}

async fn ignore_question(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let sub = ignore(&state.records, &org, &id, &email).await?;
    Ok(Json(json!({ "submission": view(&sub) })))
}

// ---------- reported problems ----------

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ProblemInput {
    pub reporter: String,
    pub email: String,
    pub phone: String,
    pub category: String,
    pub message: String,
    pub screenshots: Vec<Value>,
    pub platform: Option<String>,
    pub app_version: String,
    pub device_os: String,
    pub device_model: String,
    pub source_screen: String,
    pub city: String,
}

pub async fn file_problem(
    records: &Records,
    org: &str,
    mut values: Values,
    category: &str,
    message: &str,
    screenshots: &[Value],
    email: &str,
) -> ApiResult<RecordView> {
    let s = settings(records, org).await?;
    let (label, keep) = rules::check_report(&s.problem, category, message, screenshots.len())
        .map_err(ApiError::invalid)?;
    let existing = records.all(org, "problems", &Map::new()).await?;
    let seq = rules::next_report_seq(
        existing
            .iter()
            .filter_map(|r| r.values.get("reportNo").and_then(Value::as_str)),
    );
    let no = rules::report_no(seq);
    values.insert("reportNo".into(), json!(no));
    values.insert("category".into(), json!(label));
    values.insert("message".into(), json!(message.trim()));
    values.insert("status".into(), json!("open"));
    values.insert("screenshots".into(), file_ids(&screenshots[..keep]));
    let made = create(records, org, "problems", values, email).await?;
    let who = text(&made.values, "reporter").unwrap_or_default();
    alert(
        records,
        org,
        "problem-reported",
        &format!("{no} {label}"),
        &format!("{who}: {}", message.trim()),
        ("problem", &made.id),
        email,
    )
    .await?;
    Ok(made)
}

fn reporter_of(input: &ProblemInput) -> ApiResult<&str> {
    [&input.reporter, &input.email]
        .into_iter()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .ok_or_else(|| field_error("reporter", "Say who reported it"))
}

/// Looks at a form before its files are used up, so that a corrected form can send them again.
pub fn check_problem(input: &ProblemInput, s: &Settings) -> ApiResult<()> {
    reporter_of(input)?;
    rules::check_report(&s.problem, &input.category, &input.message, 0)
        .map(|_| ())
        .map_err(ApiError::invalid)
}

/// A problem report as a form sends it, whoever filled the form in.
pub async fn take_report(
    records: &Records,
    org: &str,
    input: ProblemInput,
    email: &str,
) -> ApiResult<RecordView> {
    let reporter = reporter_of(&input)?.to_owned();
    let mut v = obj(
        json!({ "reporter": reporter, "platform": input.platform.unwrap_or_else(|| "web".into()) }),
    );
    for (k, val) in [
        ("email", &input.email),
        ("phone", &input.phone),
        ("appVersion", &input.app_version),
        ("deviceOs", &input.device_os),
        ("deviceModel", &input.device_model),
        ("sourceScreen", &input.source_screen),
        ("city", &input.city),
    ] {
        if !val.trim().is_empty() {
            v.insert(k.into(), json!(val.trim()));
        }
    }
    file_problem(
        records,
        org,
        v,
        &input.category,
        &input.message,
        &input.screenshots,
        email,
    )
    .await
}

async fn report_problem(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<ProblemInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let made = take_report(&state.records, &org, input, &email).await?;
    Ok((StatusCode::CREATED, Json(json!({ "problem": view(&made) }))))
}

// ---------- learnings ----------

/// The video a learning is saved with: one sent from a device, looked at again against the Settings rules as they are
/// now, or None for a link. A sent video fills in the length.
async fn video_of(
    records: &Records,
    org: &str,
    input: &mut LearningInput,
    rules: &rules::LearningRules,
    learning: Option<&str>,
) -> ApiResult<Option<Document>> {
    let Some(key) = input
        .video_file
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
    else {
        return Ok(None);
    };
    let meta = kept_video(records, org, key, "videoFile", rules, learning).await?;
    if let Ok(s) = meta.get_i64("seconds") {
        #[allow(clippy::cast_precision_loss)]
        let s = s as f64;
        input.duration_sec = Some(s);
    }
    input.video_url = String::new();
    Ok(Some(meta))
}

/// A video sent from a device, judged again against the Settings rules as they are now; a refusal names `field`.
async fn kept_video(
    records: &Records,
    org: &str,
    key: &str,
    field: &str,
    rules: &rules::LearningRules,
    learning: Option<&str>,
) -> ApiResult<Document> {
    let gone = || field_error(field, "The video is no longer there. Send it again.");
    let meta = video::meta(records, org, key).await?.ok_or_else(gone)?;
    if meta.get_str("learning").is_ok_and(|l| Some(l) != learning) {
        return Err(field_error(
            field,
            "This video belongs to another learning.",
        ));
    }
    let kind = probe::Kind::of_mime(meta.get_str("mime").unwrap_or_default()).ok_or_else(gone)?;
    let seconds = meta.get_i64("seconds").ok();
    #[allow(clippy::cast_precision_loss)]
    let facts = probe::Facts {
        seconds: seconds.map(|s| s as f64),
        size: meta
            .get_i64("width")
            .ok()
            .zip(meta.get_i64("height").ok())
            .and_then(|(w, h)| Some((u32::try_from(w).ok()?, u32::try_from(h).ok()?))),
    };
    let wrong = video::judge(
        meta.get_str("name").unwrap_or_default(),
        kind,
        &facts,
        meta.get_i64("size").unwrap_or(0),
        rules,
    );
    if let Some(why) = wrong.get("video") {
        return Err(field_error(field, why.clone()));
    }
    Ok(meta)
}

/// The videos sent for the other languages, by key; each fills in its version's length.
async fn versions_of(
    records: &Records,
    org: &str,
    input: &mut LearningInput,
    rules: &rules::LearningRules,
    learning: Option<&str>,
) -> ApiResult<HashMap<String, Document>> {
    let mut metas = HashMap::new();
    for (i, v) in input.audio_versions.iter_mut().enumerate() {
        let Some(key) = v.file.clone().filter(|k| !k.trim().is_empty()) else {
            continue;
        };
        let field = format!("audioVersions.{i}.file");
        let meta = kept_video(records, org, key.trim(), &field, rules, learning).await?;
        #[allow(clippy::cast_precision_loss)]
        if let Ok(s) = meta.get_i64("seconds") {
            v.duration_sec = Some(s as f64);
        }
        metas.insert(key.trim().to_owned(), meta);
    }
    Ok(metas)
}

/// Every check of a learning: the fixed ones, the Settings rules and its other languages.
fn learning_problems(
    records: &Records,
    org: &str,
    input: &LearningInput,
    rules: &rules::LearningRules,
    previous: Option<&str>,
    mut e: FieldErrors,
) -> ApiResult<()> {
    e.extend(rules::check_learning(input, rules, previous));
    e.extend(crate::versions::check(
        input,
        rules,
        &languages_of(records, org),
    ));
    check(e)
}

/// The values of the learnings' language list.
fn languages_of(records: &Records, org: &str) -> Vec<String> {
    records
        .choices(org, "learnings", "language")
        .into_iter()
        .map(|(v, _)| v)
        .collect()
}

/// The sent videos of a learning that are no longer held go; the ones held stay for good.
async fn keep_versions(
    records: &Records,
    id: &str,
    before: &[String],
    now: &HashMap<String, Document>,
) -> ApiResult<()> {
    for key in now.keys() {
        video::attach(records, key, id).await?;
    }
    for old in before.iter().filter(|k| !now.contains_key(*k)) {
        video::discard(records, old).await;
    }
    Ok(())
}

fn learning_values(
    input: &LearningInput,
    video: Option<&Document>,
    metas: &HashMap<String, Document>,
) -> Values {
    let mut v = obj(json!({
        "title": input.title.trim(), "description": input.description.trim(), "topic": input.topic.trim(),
        "language": input.language.clone().unwrap_or_else(|| "en".into()), "videoUrl": input.video_url.trim(),
        "durationSec": input.duration_sec.unwrap_or(0.0), "status": input.status.clone().unwrap_or_else(|| "draft".into()),
        "sortOrder": input.sort_order.unwrap_or(0.0),
    }));
    let held = video.map_or_else(
        || json!({ "videoFile": null, "videoMime": null, "videoWidth": null, "videoHeight": null, "videoBytes": null }),
        video::values,
    );
    v.extend(obj(held));
    v.insert(
        "audioVersions".into(),
        crate::versions::stored(&input.audio_versions, metas),
    );
    v.insert(
        "thumbnail".into(),
        match &input.thumbnail {
            Some(Value::String(id)) => json!({ "id": id }),
            Some(Value::Object(o)) => o.get("id").map_or(Value::Null, |id| json!({ "id": id })),
            _ => Value::Null,
        },
    );
    v
}

async fn create_learning(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(mut input): Json<LearningInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let s = settings(records, &org).await?;
    let video = video_of(records, &org, &mut input, &s.learning, None).await?;
    let metas = versions_of(records, &org, &mut input, &s.learning, None).await?;
    let (placed, mut wrong) = playlists::place(records, &org, None, &input.placement).await?;
    let held = placed_chapters(&input, &mut wrong);
    learning_problems(records, &org, &input, &s.learning, None, wrong)?;
    let mut v = learning_values(&input, video.as_ref(), &metas);
    v.extend(placed);
    v.extend(held);
    for m in rules::METRICS {
        v.insert(m.into(), json!(0));
    }
    let made = create(records, &org, "learnings", v, &email).await?;
    if let Some(m) = &video {
        video::attach(records, m.get_str("_id").unwrap_or_default(), &made.id).await?;
    }
    keep_versions(records, &made.id, &[], &metas).await?;
    playlists::announce(records, &org, &made, false, &email).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "learning": view(&made) })),
    ))
}

#[derive(Deserialize)]
struct LearningUpdate {
    #[serde(flatten)]
    input: LearningInput,
    version: i64,
}

async fn update_learning(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(mut body): Json<LearningUpdate>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let current = live(records, &org, "learnings", &id).await?;
    if current.version != body.version {
        return Err(ApiError::conflict(view(&current)));
    }
    let s = settings(records, &org).await?;
    let previous = text(&current.values, "videoUrl");
    let video = video_of(records, &org, &mut body.input, &s.learning, Some(&id)).await?;
    let metas = versions_of(records, &org, &mut body.input, &s.learning, Some(&id)).await?;
    let (placed, mut wrong) =
        playlists::place(records, &org, Some(&current.values), &body.input.placement).await?;
    let held = placed_chapters(&body.input, &mut wrong);
    learning_problems(
        records,
        &org,
        &body.input,
        &s.learning,
        previous.as_deref(),
        wrong,
    )?;
    let mut set = learning_values(&body.input, video.as_ref(), &metas);
    set.extend(placed);
    set.extend(held);
    let saved = save(records, &org, "learnings", &current, set, &email).await?;
    playlists::announce(records, &org, &saved, false, &email).await?;
    keep_versions(
        records,
        &id,
        &crate::versions::files(&current.values),
        &metas,
    )
    .await?;
    let kept = video.as_ref().and_then(|m| m.get_str("_id").ok());
    if let Some(key) = kept {
        video::attach(records, key, &id).await?;
    }
    match text(&current.values, "videoFile") {
        Some(old) if Some(old.as_str()) != kept => video::discard(records, &old).await,
        _ => {}
    }
    Ok(Json(json!({ "learning": view(&saved) })))
}

/// Puts the other languages of a learning in place of the ones it has (`versions.rs`); an empty list takes them off.
pub async fn set_versions(
    records: &Records,
    org: &str,
    id: &str,
    list: Vec<crate::versions::AudioVersion>,
    email: &str,
) -> ApiResult<RecordView> {
    let current = live(records, org, "learnings", id).await?;
    let s = settings(records, org).await?;
    let mut input = LearningInput {
        language: text(&current.values, "language"),
        duration_sec: rules::number(&current.values, "durationSec"),
        audio_versions: list,
        ..LearningInput::default()
    };
    let metas = versions_of(records, org, &mut input, &s.learning, Some(id)).await?;
    check(crate::versions::check(
        &input,
        &s.learning,
        &languages_of(records, org),
    ))?;
    let set =
        obj(json!({ "audioVersions": crate::versions::stored(&input.audio_versions, &metas) }));
    let saved = save(records, org, "learnings", &current, set, email).await?;
    keep_versions(
        records,
        id,
        &crate::versions::files(&current.values),
        &metas,
    )
    .await?;
    Ok(saved)
}

/// The chapters of an edit, checked against the video's length: what to keep, and the problems added to `wrong`.
fn placed_chapters(input: &LearningInput, wrong: &mut FieldErrors) -> Values {
    let mut out = Values::new();
    if let Some(list) = &input.chapters {
        let (kept, e) = playlists::chapters(list, input.duration_sec);
        wrong.extend(e);
        out.insert("chapters".into(), kept);
    }
    out
}

/// Changes who may watch a learning, its area and its playlist; what is left out stays as it is.
pub async fn set_placement(
    records: &Records,
    org: &str,
    id: &str,
    asked: &crate::audience::Placement,
    email: &str,
) -> ApiResult<RecordView> {
    let current = live(records, org, "learnings", id).await?;
    let (set, wrong) = playlists::place(records, org, Some(&current.values), asked).await?;
    check(wrong)?;
    let saved = save(records, org, "learnings", &current, set, email).await?;
    playlists::announce(records, org, &saved, false, email).await?;
    Ok(saved)
}

/// Puts the chapters of a learning in place of the ones it has; an empty list takes them off.
pub async fn set_chapters(
    records: &Records,
    org: &str,
    id: &str,
    list: &[crate::audience::Chapter],
    email: &str,
) -> ApiResult<RecordView> {
    let current = live(records, org, "learnings", id).await?;
    let (kept, wrong) = playlists::chapters(list, number(&current.values, "durationSec"));
    check(wrong)?;
    let set = obj(json!({ "chapters": kept }));
    let saved = save(records, org, "learnings", &current, set, email).await?;
    playlists::announce(records, org, &saved, false, email).await?;
    Ok(saved)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ChaptersInput {
    chapters: Vec<crate::audience::Chapter>,
}

async fn learning_placement(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(asked): Json<crate::audience::Placement>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = set_placement(&state.records, &org, &id, &asked, &email).await?;
    Ok(Json(json!({ "learning": view(&saved) })))
}

async fn learning_chapters(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ChaptersInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = set_chapters(&state.records, &org, &id, &input.chapters, &email).await?;
    Ok(Json(json!({ "learning": view(&saved) })))
}

/// Publishes a learning or takes it back to draft.
pub async fn publish_learning(
    records: &Records,
    org: &str,
    id: &str,
    status: &str,
    email: &str,
) -> ApiResult<RecordView> {
    if !matches!(status, "published" | "draft") {
        return Err(field_error("status", "Choose one of the options."));
    }
    let current = live(records, org, "learnings", id).await?;
    if text(&current.values, "status").as_deref() == Some(status) {
        return Ok(current);
    }
    let set = obj(json!({ "status": status }));
    let saved = save(records, org, "learnings", &current, set, email).await?;
    playlists::announce(records, org, &saved, false, email).await?;
    Ok(saved)
}

async fn learning_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<StatusInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let saved = publish_learning(&state.records, &org, &id, &input.status, &email).await?;
    Ok(Json(json!({ "learning": view(&saved) })))
}

/// Takes a learning off every list. What people watched stays in the insights.
/// Puts a record in the bin.
pub async fn remove(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    email: &str,
) -> ApiResult<()> {
    let current = live(records, org, module, id).await?;
    match records
        .set_deleted(
            org,
            module,
            id,
            true,
            Some(current.version),
            &Actor::person(email),
        )
        .await?
    {
        Outcome::Done(_) => Ok(()),
        Outcome::Conflict(now) => Err(ApiError::conflict(view(&now))),
        Outcome::NotFound => Err(ApiError::not_found("This is not here any more.")),
    }
}

pub async fn remove_learning(records: &Records, org: &str, id: &str, email: &str) -> ApiResult<()> {
    let held = live(records, org, "learnings", id).await?;
    remove(records, org, "learnings", id, email).await?;
    if let Some(key) = text(&held.values, "videoFile") {
        video::discard(records, &key).await;
    }
    for key in crate::versions::files(&held.values) {
        video::discard(records, &key).await;
    }
    crate::progress::forget(records, org, id).await?;
    crate::team::forget(records, org, id).await?;
    playlists::announce(records, org, &held, true, email).await?;
    crate::subtitles::delete_all(records, org, id, email).await
}

async fn delete_learning(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let (email, _) = person(&state, &headers, &org).await?;
    remove_learning(&state.records, &org, &id, &email).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ActivityInput {
    kind: String,
    viewer: String,
    completed: Option<bool>,
    comment: String,
}

async fn learning_activity(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ActivityInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let (email, _) = person(&state, &headers, &org).await?;
    let records = &state.records;
    let s = settings(records, &org).await?;
    rules::check_activity(&input.kind, &input.comment, &s.learning)
        .map_err(|m| field_error("kind", m))?;
    let viewer = if input.viewer.trim().is_empty() {
        email.clone()
    } else {
        input.viewer.trim().to_owned()
    };
    if !is_email(&viewer) {
        return Err(field_error("viewer", "Enter a valid email"));
    }
    live(records, &org, "learnings", &id).await?;
    let mut v = obj(
        json!({ "viewer": viewer, "learning": id, "kind": input.kind, "day": rules::day_at(now_ms(), s.utc_offset_minutes) }),
    );
    if let Some(c) = input.completed {
        v.insert("completed".into(), json!(c));
    }
    if input.kind == "comment" {
        v.insert("comment".into(), json!(input.comment.trim()));
    }
    let made = create(records, &org, "learning-activity", v, &email).await?;
    bump(
        records,
        &org,
        &id,
        rules::metric_of(&input.kind).unwrap_or("views"),
        1,
        &email,
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "activity": view(&made) })),
    ))
}

/// Adds `delta` to a counter of a learning (never below zero); another write in between is read again, up to three times.
pub async fn bump(
    records: &Records,
    org: &str,
    id: &str,
    metric: &str,
    delta: i64,
    email: &str,
) -> ApiResult<()> {
    let Some(mut current) = records.get(org, "learnings", id).await? else {
        return Ok(());
    };
    for _ in 0..3 {
        #[allow(clippy::cast_precision_loss)]
        let n = (number(&current.values, metric).unwrap_or(0.0) + delta as f64).max(0.0);
        let mut values = current.values.clone();
        values.insert(metric.into(), json!(n));
        match records
            .update(
                org,
                "learnings",
                id,
                &values,
                current.version,
                &Actor::person(email),
            )
            .await?
        {
            Outcome::Conflict(fresh) => current = fresh,
            Outcome::Done(_) | Outcome::NotFound => break,
        }
    }
    Ok(())
}

async fn learning_insights(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    person(&state, &headers, &org).await?;
    let records = &state.records;
    let days = rules::window(
        q.get("from").map_or("", String::as_str),
        q.get("to").map_or("", String::as_str),
    )
    .map_err(ApiError::bad_request)?;
    let topics: HashMap<String, String> = records
        .all(&org, "learning-topics", &Map::new())
        .await?
        .into_iter()
        .map(|t| (t.id.clone(), text(&t.values, "label").unwrap_or_default()))
        .collect();
    let only = q
        .get("learning")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let all = records.all(&org, "learnings", &Map::new()).await?;
    if let Some(id) = only
        && !all.iter().any(|l| l.id == id)
    {
        return Err(ApiError::not_found("Learning not found"));
    }
    let learnings: Vec<LearningFacts> = all
        .iter()
        .filter(|l| only.is_none_or(|id| l.id == id))
        .map(|l| {
            let topic = text(&l.values, "topic").unwrap_or_default();
            LearningFacts {
                id: l.id.clone(),
                title: text(&l.values, "title").unwrap_or_default(),
                topic_label: topics.get(&topic).cloned().unwrap_or_else(|| topic.clone()),
                topic,
                language: text(&l.values, "language").unwrap_or_default(),
                status: text(&l.values, "status").unwrap_or_default(),
            }
        })
        .collect();
    let activity: Vec<Activity> = records
        .all(&org, "learning-activity", &Map::new())
        .await?
        .into_iter()
        .map(|a| Activity {
            learning: text(&a.values, "learning").unwrap_or_default(),
            kind: text(&a.values, "kind").unwrap_or_default(),
            day: text(&a.values, "day").unwrap_or_default(),
            viewer: text(&a.values, "viewer").unwrap_or_default(),
            completed: flag(&a.values, "completed"),
        })
        .collect();
    Ok(Json(rules::insights(&days, &learnings, &activity)))
}

// ---------- mail automation ----------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuleInput {
    reply_template: String,
    #[serde(default)]
    ai_enabled: bool,
    ticket_type: String,
    #[serde(default = "yes")]
    active: bool,
    sla_min_hours: f64,
    sla_max_hours: f64,
    /// Takes the mails of the inbox connected in Integrations; left out, it stays as it is.
    from_inbox: Option<bool>,
    version: i64,
}

fn yes() -> bool {
    true
}

async fn save_mail_rule(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<RuleInput>,
) -> ApiResult<Json<Value>> {
    let (email, manager) = person(&state, &headers, &org).await?;
    mail_rules::managers(manager)?;
    let records = &state.records;
    let current = live(records, &org, "mailboxes", &id).await?;
    if current.version != input.version {
        return Err(ApiError::conflict(view(&current)));
    }
    let mut e = rules::check_mail_rule(
        &input.reply_template,
        input.sla_min_hours,
        input.sla_max_hours,
    );
    if !matches!(input.ticket_type.as_str(), "support" | "problem") {
        e.insert("ticketType".into(), "Choose one of the options.".into());
    }
    check(e)?;
    let from_inbox = input.from_inbox.or(flag(&current.values, "fromInbox"));
    let rule = obj(json!({
        "replyTemplate": input.reply_template.trim(), "aiEnabled": input.ai_enabled, "ticketType": input.ticket_type,
        "active": input.active, "slaMinHours": input.sla_min_hours, "slaMaxHours": input.sla_max_hours,
        "fromInbox": from_inbox,
    }));
    let saved = save(records, &org, "mailboxes", &current, rule, &email).await?;
    Ok(Json(json!({ "mailbox": view(&saved) })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewInput {
    #[serde(default)]
    mailbox: String,
    reply_template: String,
    sla_min_hours: f64,
    sla_max_hours: f64,
    #[serde(default)]
    ai_enabled: bool,
}

#[allow(clippy::cast_possible_truncation)]
pub fn hours(n: f64) -> i64 {
    n.round() as i64
}

async fn mail_preview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<PreviewInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    let mailbox = if input.mailbox.trim().is_empty() {
        "support@example.com"
    } else {
        input.mailbox.trim()
    };
    let ctx = rules::preview_context();
    let vars = rules::template_variables(
        mailbox,
        hours(input.sla_min_hours),
        hours(input.sla_max_hours),
        &ctx,
    );
    let template = rules::render_template(&input.reply_template, &vars);
    if input.ai_enabled {
        // The sample email has no text of its own: its subject says what it is about.
        return Ok(Json(
            match crate::ask::word_reply(
                &state.records,
                &org,
                &template,
                &ctx,
                &ctx.subject,
                &email,
            )
            .await
            {
                Ok(text) => json!({ "text": text, "byAi": true }),
                Err(e) => json!({ "text": template, "byAi": false, "note": e.message }),
            },
        ));
    }
    Ok(Json(json!({ "text": template, "byAi": false })))
}

/// The latest email threads of every mailbox (or of one), newest first: who wrote, what was answered and how their
/// ticket or report stands now.
pub async fn threads_of(records: &Records, org: &str, mailbox: Option<&str>) -> ApiResult<Value> {
    let mut filters = vec![("kind".to_owned(), "auto-reply".to_owned())];
    if let Some(m) = mailbox.map(str::trim).filter(|m| !m.is_empty()) {
        filters.push(("mailbox".into(), m.to_owned()));
    }
    let (sent, _) = records
        .list(
            org,
            "outbox",
            &ListQuery {
                page: 1,
                page_size: 25,
                filters,
                ..ListQuery::default()
            },
        )
        .await?;
    let mut items = Vec::new();
    for o in &sent {
        let v = &o.values;
        let (module, id) = match (text(v, "ticket"), text(v, "problem")) {
            (Some(t), _) => ("tickets", t),
            (None, Some(p)) => ("problems", p),
            (None, None) => ("", String::new()),
        };
        let about = if module.is_empty() {
            None
        } else {
            records
                .get(org, module, &id)
                .await?
                .filter(|r| r.deleted_at.is_none())
        };
        items.push(json!({
            "id": o.id, "fromName": text(v, "fromName"), "fromEmail": text(v, "fromEmail"),
            "subject": text(v, "subject").map(|s| s.trim_start_matches("Re: ").to_owned()),
            "mailbox": o.refs.get("mailbox").and_then(|m| m["title"].as_str()),
            "reference": text(v, "ticketNo"), "byAi": flag(v, "byAi") == Some(true), "reply": text(v, "status"),
            "at": o.created_at,
            "ticket": (module == "tickets" && about.is_some()).then_some(&id),
            "problem": (module == "problems" && about.is_some()).then_some(&id),
            "status": about.as_ref().and_then(|r| text(&r.values, "status")),
        }));
    }
    Ok(json!({ "items": items }))
}

async fn mail_threads(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    person(&state, &headers, &org).await?;
    let mailbox = q.get("mailbox").map(String::as_str);
    Ok(Json(threads_of(&state.records, &org, mailbox).await?))
}

async fn mail_inbound(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(input): Json<InboundInput>,
) -> ApiResult<Json<Value>> {
    let (email, _) = person(&state, &headers, &org).await?;
    Ok(Json(
        receive_mail(&state.records, &org, &input, &email).await?,
    ))
}
