//! The Client portal's actions: tickets and their chat, projects with milestones and updates, invoices and the
//! payments clients report. Each one checks who may do it, saves through the engine and publishes a signal so
//! every open screen of the organization refreshes.

use crate::Client;
use crate::fmt::{text, today};
use crate::signals::publish;
use crate::store::{
    Values, Viewer, all, body_number, body_text, create, field_error, live, next_number, ref_id,
    refuse, save, viewer,
};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::{Extension, Json};
use chrono::{SecondsFormat, Utc};
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use serde_json::{Value, json};
use std::sync::Arc;

pub type Ext = Extension<Arc<Client>>;
type Created = ApiResult<(StatusCode, Json<Value>)>;

const MAX_MESSAGE: usize = 5000;
const MAX_SUBJECT: usize = 200;

pub const TICKET_CATEGORIES: [(&str, &str); 5] = [
    ("general", "General"),
    ("billing", "Billing"),
    ("project", "Project"),
    ("technical", "Technical"),
    ("feature-request", "Feature request"),
];
pub const TICKET_PRIORITIES: [(&str, &str); 4] = [
    ("low", "Low"),
    ("normal", "Normal"),
    ("high", "High"),
    ("urgent", "Urgent"),
];
pub const TICKET_STATUSES: [(&str, &str); 4] = [
    ("open", "Open"),
    ("awaiting-client", "Awaiting your reply"),
    ("resolved", "Resolved"),
    ("closed", "Closed"),
];
pub const PROJECT_STATUSES: [(&str, &str); 5] = [
    ("planning", "Planning"),
    ("in-progress", "In progress"),
    ("on-hold", "On hold"),
    ("completed", "Completed"),
    ("cancelled", "Cancelled"),
];
pub const MILESTONE_STATUSES: [(&str, &str); 3] = [
    ("pending", "Pending"),
    ("in-progress", "In progress"),
    ("done", "Done"),
];
pub const INVOICE_STATUSES: [(&str, &str); 4] = [
    ("issued", "Issued"),
    ("payment-submitted", "Payment submitted"),
    ("paid", "Paid"),
    ("cancelled", "Cancelled"),
];
pub const PAYMENT_METHODS: [(&str, &str); 5] = [
    ("upi", "UPI"),
    ("bank-transfer", "Bank transfer"),
    ("card", "Card"),
    ("cheque", "Cheque"),
    ("other", "Other"),
];
/// Every way a payment can arrive: the ones a client reports, and Razorpay (paid online, confirmed by Razorpay).
pub const ALL_PAYMENT_METHODS: [(&str, &str); 6] = [
    ("upi", "UPI"),
    ("bank-transfer", "Bank transfer"),
    ("card", "Card"),
    ("cheque", "Cheque"),
    ("other", "Other"),
    ("razorpay", "Razorpay (online)"),
];
pub const PAYMENT_STATUSES: [(&str, &str); 3] = [
    ("submitted", "Submitted"),
    ("confirmed", "Confirmed"),
    ("rejected", "Rejected"),
];

pub fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn obj(v: Value) -> Values {
    v.as_object().cloned().unwrap_or_default()
}

fn one_of(body: &Value, key: &str, options: &[(&str, &str)], default: &str) -> ApiResult<String> {
    match body_text(body, key) {
        None => Ok(default.to_owned()),
        Some(v) if options.iter().any(|(o, _)| *o == v) => Ok(v),
        Some(_) => Err(field_error(key, "Choose one of the options.")),
    }
}

fn required(body: &Value, key: &str, max: usize, what: &str) -> ApiResult<String> {
    let v = body_text(body, key).ok_or_else(|| field_error(key, format!("Enter {what}.")))?;
    if v.chars().count() > max {
        return Err(field_error(key, format!("Keep it under {max} characters.")));
    }
    Ok(v)
}

async fn signal(c: &Client, s: &AppState, org: &str, name: &str, data: Value) {
    publish(&c.hub, &s.records.db, org, name, data).await;
}

// ---------- support ----------

pub async fn open_ticket(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Created {
    let v = viewer(&s, &headers, &org).await?;
    Ok((
        StatusCode::CREATED,
        Json(do_open_ticket(&s, &c, &org, &v, &body).await?),
    ))
}

pub(crate) async fn do_open_ticket(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    body: &Value,
) -> ApiResult<Value> {
    let subject = required(body, "subject", MAX_SUBJECT, "a subject")?;
    let message = required(body, "body", MAX_MESSAGE, "what you need")?;
    let category = one_of(body, "category", &TICKET_CATEGORIES, "general")?;
    let priority = one_of(body, "priority", &TICKET_PRIORITIES, "normal")?;
    let project = body_text(body, "project");
    if let Some(p) = &project {
        live(&s.records, org, "projects", p).await?;
    }
    let n = next_number(&s.records, org, "ticket").await?;
    let mut values = obj(json!({
        "subject": subject, "number": format!("T-{n:04}"), "category": category, "priority": priority,
        "status": "open", "requester": &v.email, "lastMessageAt": now(), "messageCount": 1, "lastFrom": v.side(),
    }));
    if let Some(p) = project {
        values.insert("project".into(), Value::String(p));
    }
    let ticket = create(&s.records, org, "tickets", values, &v.email).await?;
    add_message(s, org, &ticket.id, v, message).await?;
    signal(
        c,
        s,
        org,
        "ticket.created",
        json!({ "ticketId": ticket.id }),
    )
    .await;
    Ok(
        json!({ "id": ticket.id, "number": ticket.values.get("number"), "route": format!("ticket/{}", ticket.id) }),
    )
}

async fn add_message(
    s: &AppState,
    org: &str,
    ticket: &str,
    v: &Viewer,
    body: String,
) -> ApiResult<()> {
    create(
        &s.records,
        org,
        "ticket-messages",
        obj(json!({ "author": &v.email, "ticket": ticket, "authorName": v.name, "role": v.side(), "body": body })),
        &v.email,
    )
    .await
    .map(|_| ())
}

pub async fn post_message(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Created {
    let v = viewer(&s, &headers, &org).await?;
    Ok((
        StatusCode::CREATED,
        Json(do_post_message(&s, &c, &org, &v, &id, &body).await?),
    ))
}

pub(crate) async fn do_post_message(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    id: &str,
    body: &Value,
) -> ApiResult<Value> {
    let message = required(body, "body", MAX_MESSAGE, "a message")?;
    let ticket = live(&s.records, org, "tickets", id).await?;
    let status = text(&ticket.values, "status").unwrap_or_default();
    if status == "closed" {
        return Err(refuse("This ticket is closed. Reopen it to write again."));
    }
    add_message(s, org, id, v, message).await?;
    let count = crate::fmt::number(&ticket.values, "messageCount").unwrap_or(0.0) + 1.0;
    // The team's reply waits for the client; a client's message (also on a resolved ticket) goes back to the team.
    let next = if v.staff { "awaiting-client" } else { "open" };
    save(
        &s.records,
        org,
        "tickets",
        &ticket,
        obj(json!({ "lastMessageAt": now(), "messageCount": count, "lastFrom": v.side(), "status": next })),
        &v.email,
    )
    .await?;
    signal(c, s, org, "ticket.message", json!({ "ticketId": id })).await;
    Ok(json!({ "ok": true }))
}

pub async fn ticket_status(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&s, &headers, &org).await?;
    do_ticket_status(&s, &c, &org, &v, &id, &body)
        .await
        .map(Json)
}

pub(crate) async fn do_ticket_status(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    id: &str,
    body: &Value,
) -> ApiResult<Value> {
    let status = one_of(body, "status", &TICKET_STATUSES, "")?;
    if status.is_empty() {
        return Err(field_error("status", "Choose a status."));
    }
    if status == "awaiting-client" {
        v.require_staff()?;
    }
    let ticket = live(&s.records, org, "tickets", id).await?;
    let saved = save(
        &s.records,
        org,
        "tickets",
        &ticket,
        obj(json!({ "status": status })),
        &v.email,
    )
    .await?;
    signal(c, s, org, "ticket.updated", json!({ "ticketId": id })).await;
    Ok(json!({ "id": saved.id, "status": status }))
}

/// The ticket's chat for a `chat` component.
pub async fn ticket_thread(
    State(s): State<AppState>,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let v = viewer(&s, &headers, &org).await?;
    thread_of(&s, &org, &v, &id).await.map(Json)
}

pub(crate) async fn thread_of(s: &AppState, org: &str, v: &Viewer, id: &str) -> ApiResult<Value> {
    let ticket = live(&s.records, org, "tickets", id).await?;
    let messages = all(&s.records, org, "ticket-messages", &[("ticket", json!(id))]).await?;
    let items: Vec<Value> = messages
        .iter()
        .map(|m| {
            let author = text(&m.values, "author").unwrap_or_default();
            json!({
                "id": m.id,
                "body": text(&m.values, "body").unwrap_or_default(),
                "authorName": text(&m.values, "authorName").unwrap_or_else(|| author.clone()),
                "role": text(&m.values, "role").unwrap_or_else(|| "client".into()),
                "mine": author == v.email,
                "at": m.created_at,
            })
        })
        .collect();
    let open = text(&ticket.values, "status").as_deref() != Some("closed");
    Ok(json!({ "messages": items, "canSend": open }))
}

// ---------- projects ----------

pub async fn create_project(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Created {
    let v = viewer(&s, &headers, &org).await?;
    Ok((
        StatusCode::CREATED,
        Json(do_create_project(&s, &c, &org, &v, &body).await?),
    ))
}

pub(crate) async fn do_create_project(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    body: &Value,
) -> ApiResult<Value> {
    v.require_staff()?;
    let mut values = obj(json!({
        "name": required(body, "name", 200, "a name")?,
        "status": one_of(body, "status", &PROJECT_STATUSES, "planning")?,
        "progress": 0,
    }));
    for key in ["summary", "startDate", "dueDate", "manager"] {
        if let Some(t) = body_text(body, key) {
            values.insert(key.into(), Value::String(t));
        }
    }
    if let Some(b) = body_number(body, "budget") {
        values.insert("budget".into(), json!(b));
    }
    let p = create(&s.records, org, "projects", values, &v.email).await?;
    signal(c, s, org, "project.updated", json!({ "projectId": p.id })).await;
    Ok(json!({ "id": p.id, "route": format!("project/{}", p.id) }))
}

pub async fn update_project(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&s, &headers, &org).await?;
    do_update_project(&s, &c, &org, &v, &id, &body)
        .await
        .map(Json)
}

pub(crate) async fn do_update_project(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    id: &str,
    body: &Value,
) -> ApiResult<Value> {
    v.require_staff()?;
    let p = live(&s.records, org, "projects", id).await?;
    let mut set = Values::new();
    if body_text(body, "status").is_some() {
        set.insert(
            "status".into(),
            json!(one_of(body, "status", &PROJECT_STATUSES, "")?),
        );
    }
    if let Some(n) = body_number(body, "progress") {
        if !(0.0..=100.0).contains(&n) {
            return Err(field_error("progress", "Enter a number from 0 to 100."));
        }
        set.insert("progress".into(), json!(n.round()));
    }
    for key in ["summary", "dueDate", "manager"] {
        if let Some(t) = body_text(body, key) {
            set.insert(key.into(), Value::String(t));
        }
    }
    let saved = save(&s.records, org, "projects", &p, set, &v.email).await?;
    signal(c, s, org, "project.updated", json!({ "projectId": id })).await;
    Ok(json!({ "id": saved.id }))
}

/// Progress follows the milestones: the share of them that are done.
async fn follow_milestones(s: &AppState, org: &str, project: &str, email: &str) -> ApiResult<()> {
    let ms = all(
        &s.records,
        org,
        "milestones",
        &[("project", json!(project))],
    )
    .await?;
    if ms.is_empty() {
        return Ok(());
    }
    let done = ms
        .iter()
        .filter(|m| text(&m.values, "status").as_deref() == Some("done"))
        .count();
    #[allow(clippy::cast_precision_loss)]
    let progress = (done as f64 * 100.0 / ms.len() as f64).round();
    let p = live(&s.records, org, "projects", project).await?;
    if crate::fmt::number(&p.values, "progress") != Some(progress) {
        save(
            &s.records,
            org,
            "projects",
            &p,
            obj(json!({ "progress": progress })),
            email,
        )
        .await?;
    }
    Ok(())
}

pub async fn add_milestone(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Created {
    let v = viewer(&s, &headers, &org).await?;
    Ok((
        StatusCode::CREATED,
        Json(do_add_milestone(&s, &c, &org, &v, &id, &body).await?),
    ))
}

pub(crate) async fn do_add_milestone(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    id: &str,
    body: &Value,
) -> ApiResult<Value> {
    v.require_staff()?;
    live(&s.records, org, "projects", id).await?;
    let mut values = obj(
        json!({ "title": required(body, "title", 200, "a title")?, "project": id, "status": "pending" }),
    );
    if let Some(d) = body_text(body, "dueDate") {
        values.insert("dueDate".into(), Value::String(d));
    }
    let m = create(&s.records, org, "milestones", values, &v.email).await?;
    follow_milestones(s, org, id, &v.email).await?;
    signal(c, s, org, "project.updated", json!({ "projectId": id })).await;
    Ok(json!({ "id": m.id }))
}

pub async fn milestone_status(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&s, &headers, &org).await?;
    do_milestone_status(&s, &c, &org, &v, &id, &body)
        .await
        .map(Json)
}

pub(crate) async fn do_milestone_status(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    id: &str,
    body: &Value,
) -> ApiResult<Value> {
    v.require_staff()?;
    let status = one_of(body, "status", &MILESTONE_STATUSES, "done")?;
    let m = live(&s.records, org, "milestones", id).await?;
    save(
        &s.records,
        org,
        "milestones",
        &m,
        obj(json!({ "status": status })),
        &v.email,
    )
    .await?;
    let project = ref_id(&m.values, "project").unwrap_or_default();
    follow_milestones(s, org, &project, &v.email).await?;
    signal(
        c,
        s,
        org,
        "project.updated",
        json!({ "projectId": project }),
    )
    .await;
    Ok(json!({ "id": id, "status": status }))
}

pub async fn post_update(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Created {
    let v = viewer(&s, &headers, &org).await?;
    Ok((
        StatusCode::CREATED,
        Json(do_post_update(&s, &c, &org, &v, &id, &body).await?),
    ))
}

pub(crate) async fn do_post_update(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    id: &str,
    body: &Value,
) -> ApiResult<Value> {
    v.require_staff()?;
    live(&s.records, org, "projects", id).await?;
    let values = obj(json!({
        "title": required(body, "title", 200, "a title")?,
        "project": id,
        "body": required(body, "body", MAX_MESSAGE, "the update")?,
        "author": v.name,
    }));
    let u = create(&s.records, org, "project-updates", values, &v.email).await?;
    signal(c, s, org, "project.updated", json!({ "projectId": id })).await;
    Ok(json!({ "id": u.id }))
}

// ---------- invoices and payments ----------

pub async fn create_invoice(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path(org): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Created {
    let v = viewer(&s, &headers, &org).await?;
    Ok((
        StatusCode::CREATED,
        Json(do_create_invoice(&s, &c, &org, &v, &body).await?),
    ))
}

pub(crate) async fn do_create_invoice(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    body: &Value,
) -> ApiResult<Value> {
    v.require_staff()?;
    let title = required(body, "title", 200, "what the invoice is for")?;
    let amount = body_number(body, "amount")
        .filter(|a| *a > 0.0)
        .ok_or_else(|| field_error("amount", "Enter an amount above zero."))?;
    let number = match body_text(body, "number") {
        Some(n) => n,
        None => {
            let n = next_number(&s.records, org, "invoice").await?;
            format!("INV-{}-{n:04}", today().format("%Y"))
        }
    };
    let mut values = obj(json!({
        "title": title, "number": number, "amount": (amount * 100.0).round() / 100.0,
        "issueDate": today().to_string(), "status": "issued",
    }));
    for key in ["dueDate", "project", "payUrl", "notes"] {
        if let Some(t) = body_text(body, key) {
            values.insert(key.into(), Value::String(t));
        }
    }
    let inv = create(&s.records, org, "invoices", values, &v.email).await?;
    signal(c, s, org, "invoice.updated", json!({ "invoiceId": inv.id })).await;
    Ok(json!({ "id": inv.id, "number": number, "route": format!("invoice/{}", inv.id) }))
}

pub async fn cancel_invoice(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let v = viewer(&s, &headers, &org).await?;
    do_cancel_invoice(&s, &c, &org, &v, &id).await.map(Json)
}

pub(crate) async fn do_cancel_invoice(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    id: &str,
) -> ApiResult<Value> {
    v.require_staff()?;
    let inv = live(&s.records, org, "invoices", id).await?;
    if text(&inv.values, "status").as_deref() == Some("paid") {
        return Err(refuse("A paid invoice cannot be cancelled."));
    }
    save(
        &s.records,
        org,
        "invoices",
        &inv,
        obj(json!({ "status": "cancelled" })),
        &v.email,
    )
    .await?;
    signal(c, s, org, "invoice.updated", json!({ "invoiceId": id })).await;
    Ok(json!({ "id": id, "status": "cancelled" }))
}

pub async fn submit_payment(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Created {
    let v = viewer(&s, &headers, &org).await?;
    Ok((
        StatusCode::CREATED,
        Json(do_submit_payment(&s, &c, &org, &v, &id, &body).await?),
    ))
}

pub(crate) async fn do_submit_payment(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    id: &str,
    body: &Value,
) -> ApiResult<Value> {
    v.require_manager()?;
    let inv = live(&s.records, org, "invoices", id).await?;
    let status = text(&inv.values, "status").unwrap_or_default();
    if !["issued", "payment-submitted"].contains(&status.as_str()) {
        return Err(refuse("This invoice is not waiting for a payment."));
    }
    let reference = required(body, "reference", 120, "the transaction reference")?;
    let amount = match body_number(body, "amount") {
        Some(a) if a > 0.0 => a,
        Some(_) => return Err(field_error("amount", "Enter an amount above zero.")),
        None => crate::fmt::number(&inv.values, "amount").unwrap_or(0.0),
    };
    let paid_on = body_text(body, "paidOn").unwrap_or_else(|| today().to_string());
    let method = one_of(body, "method", &PAYMENT_METHODS, "upi")?;
    let pay = create(
        &s.records,
        org,
        "payments",
        obj(json!({
            "reference": reference, "invoice": id, "amount": (amount * 100.0).round() / 100.0, "method": method,
            "paidOn": paid_on, "status": "submitted", "submittedBy": &v.email,
        })),
        &v.email,
    )
    .await?;
    save(
        &s.records,
        org,
        "invoices",
        &inv,
        obj(json!({ "status": "payment-submitted" })),
        &v.email,
    )
    .await?;
    signal(
        c,
        s,
        org,
        "invoice.updated",
        json!({ "invoiceId": id, "paymentId": pay.id }),
    )
    .await;
    Ok(json!({ "id": pay.id }))
}

pub async fn decide_payment(
    State(s): State<AppState>,
    Extension(c): Ext,
    Path((org, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Json<Value>> {
    let v = viewer(&s, &headers, &org).await?;
    do_decide_payment(&s, &c, &org, &v, &id, &body)
        .await
        .map(Json)
}

pub(crate) async fn do_decide_payment(
    s: &AppState,
    c: &Client,
    org: &str,
    v: &Viewer,
    id: &str,
    body: &Value,
) -> ApiResult<Value> {
    v.require_staff()?;
    let decision = one_of(body, "decision", &[("confirm", ""), ("reject", "")], "")?;
    if decision.is_empty() {
        return Err(field_error("decision", "Confirm or reject the payment."));
    }
    let pay = live(&s.records, org, "payments", id).await?;
    if text(&pay.values, "status").as_deref() != Some("submitted") {
        return Err(refuse("This payment was already decided."));
    }
    let mut set =
        obj(json!({ "status": if decision == "confirm" { "confirmed" } else { "rejected" } }));
    if let Some(note) = body_text(body, "note") {
        set.insert(
            "decisionNote".into(),
            Value::String(note.chars().take(500).collect()),
        );
    }
    save(&s.records, org, "payments", &pay, set, &v.email).await?;
    let invoice_id = ref_id(&pay.values, "invoice").unwrap_or_default();
    let paid_on = pay.values.get("paidOn").cloned();
    let next = settle(&s.records, org, &invoice_id, paid_on, &v.email).await?;
    signal(
        c,
        s,
        org,
        "invoice.updated",
        json!({ "invoiceId": invoice_id, "paymentId": id }),
    )
    .await;
    Ok(json!({ "id": id, "invoiceStatus": next }))
}

/// Sets an invoice's status from its payments (see [`invoice_after`]); a cancelled invoice stays cancelled.
pub async fn settle(
    records: &portal_engine::records::Records,
    org: &str,
    invoice_id: &str,
    paid_on: Option<Value>,
    actor: &str,
) -> ApiResult<&'static str> {
    let inv = live(records, org, "invoices", invoice_id).await?;
    let payments = all(records, org, "payments", &[("invoice", json!(invoice_id))]).await?;
    let confirmed: f64 = payments
        .iter()
        .filter(|p| text(&p.values, "status").as_deref() == Some("confirmed"))
        .filter_map(|p| crate::fmt::number(&p.values, "amount"))
        .sum();
    let waiting = payments
        .iter()
        .any(|p| text(&p.values, "status").as_deref() == Some("submitted"));
    let amount = crate::fmt::number(&inv.values, "amount").unwrap_or(0.0);
    let next = invoice_after(confirmed, amount, waiting);
    let mut set = obj(json!({ "status": next }));
    if next == "paid" {
        set.insert(
            "paidOn".into(),
            paid_on.unwrap_or_else(|| json!(today().to_string())),
        );
    }
    if text(&inv.values, "status").as_deref() != Some("cancelled") {
        save(records, org, "invoices", &inv, set, actor).await?;
    }
    Ok(next)
}

/// An invoice is paid once confirmed payments cover it (to the paisa), waits while a payment is being checked,
/// and is open again otherwise.
pub fn invoice_after(confirmed: f64, amount: f64, waiting: bool) -> &'static str {
    if confirmed + 0.005 >= amount && amount > 0.0 {
        "paid"
    } else if waiting {
        "payment-submitted"
    } else {
        "issued"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invoice_status_after_a_decision() {
        assert_eq!(invoice_after(1000.0, 1000.0, false), "paid");
        assert_eq!(invoice_after(999.996, 1000.0, false), "paid");
        assert_eq!(invoice_after(500.0, 1000.0, true), "payment-submitted");
        assert_eq!(invoice_after(500.0, 1000.0, false), "issued");
        assert_eq!(invoice_after(0.0, 0.0, false), "issued");
    }

    #[test]
    fn choices_and_required_text() {
        let b = json!({ "category": "billing", "bad": "nope", "subject": "x".repeat(201) });
        assert_eq!(
            one_of(&b, "category", &TICKET_CATEGORIES, "general").unwrap(),
            "billing"
        );
        assert_eq!(
            one_of(&b, "missing", &TICKET_CATEGORIES, "general").unwrap(),
            "general"
        );
        assert!(one_of(&b, "bad", &TICKET_CATEGORIES, "general").is_err());
        assert!(required(&b, "subject", 200, "a subject").is_err());
        assert!(required(&b, "missing", 200, "a subject").is_err());
        assert_eq!(
            required(&json!({ "a": " ok " }), "a", 5, "x").unwrap(),
            "ok"
        );
        assert!(now().ends_with('Z'));
    }
}
