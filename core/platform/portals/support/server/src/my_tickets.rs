//! The customer's own ticket pages (`/s/<token>`, no sign-in). Two kinds of personal link open them: `my-tickets`, sent
//! to an address that asks on the help page, lists every ticket of that address; `ticket-page`, at the end of the
//! emails about a ticket, opens that one. On them a customer reads the conversation without the team's notes, answers,
//! opens a solved ticket again, rates it and starts a new one. Reading is what the agents see as "Read".
//!
//! Both are on while Settings offers "My tickets" on the help page.

use crate::help::{self, Form, thanks};
use crate::routes::{
    self, acknowledge, add_reply, customer_may_reply, field_error, live, number_of, open_ticket,
    queue, rate, refuse, replies_of, save, settings,
};
use crate::rules::{self, TicketInput, iso, now_ms, number, parse_ms, text};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use mongodb::bson::{Bson, DateTime, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::links::{NewLink, PageCtx, PublicPage};
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

/// Every ticket of one address; the link's subject is the address.
pub const LIST: &str = "my-tickets";
/// One ticket; the link's subject is its id.
pub const ONE: &str = "ticket-page";
const LIST_VALID: Duration = Duration::from_secs(7 * 86_400);
const ONE_VALID: Duration = Duration::from_secs(90 * 86_400);
/// An address gets at most one list link in this time, however often it is asked for.
const AGAIN_MS: i64 = 5 * 60_000;
const MOST: i64 = 100;
/// New tickets one address may open from its page in an hour.
pub const NEW_PER_HOUR: u64 = 10;

/// The line that ends an email about `ticket`: its personal page. None while Settings does not offer the pages.
pub async fn page_line(
    records: &Records,
    org: &str,
    ticket: &RecordView,
    by: &str,
) -> ApiResult<Option<String>> {
    if !settings(records, org).await?.offers("tickets") {
        return Ok(None);
    }
    let new = NewLink::new(ONE, &ticket.id, by).expires_in(ONE_VALID);
    let made = records.links().create(org, new).await?;
    Ok(made
        .url
        .map(|u| format!("\n\nRead the whole conversation or answer here: {u}")))
}

async fn of_address(records: &Records, org: &str, email: &str) -> ApiResult<Vec<RecordView>> {
    let mut rows = records
        .coll("tickets")
        .find(doc! {
            "orgId": org, "deletedAt": Bson::Null, "values.email": { "$type": "string" },
            "$expr": { "$eq": [{ "$toLower": "$values.email" }, email.to_lowercase()] },
        })
        .sort(doc! { "createdAt": -1 })
        .limit(MOST)
        .await?;
    let mut found = Vec::new();
    while rows.advance().await? {
        found.push(RecordView::from_doc(&rows.deserialize_current()?));
    }
    Ok(found)
}

pub fn line_of(t: &RecordView) -> Value {
    let v = &t.values;
    let status = text(v, "status").unwrap_or_default();
    json!({
        "id": t.id, "ticketNo": number_of(t), "subject": text(v, "subject"), "status": status,
        "openedAt": t.created_at, "lastMessageAt": text(v, "lastMessageAt"),
    })
}

/// Whether the team wrote something the customer has not opened yet.
fn unread(ticket: &RecordView, replies: &[RecordView]) -> bool {
    let seen = text(&ticket.values, "customerReadAt").and_then(|t| parse_ms(&t));
    replies
        .iter()
        .filter(|r| text(&r.values, "role").as_deref() == Some("agent"))
        .filter_map(|r| parse_ms(&r.created_at))
        .any(|at| seen.is_none_or(|s| s < at))
}

/// A ticket as its customer reads it: no notes, no lines about who moved it, and the team by name, not by address.
pub async fn conversation(records: &Records, org: &str, ticket: RecordView) -> ApiResult<Value> {
    let s = settings(records, org).await?;
    let replies = replies_of(records, org, &ticket.id).await?;
    let ticket = if unread(&ticket, &replies) {
        let set = routes::obj(json!({ "customerReadAt": iso(now_ms()) }));
        let by = text(&ticket.values, "email").unwrap_or_else(|| help::VISITOR.into());
        // Someone who writes at the same moment wins; the next visit notes the reading.
        save(records, org, "tickets", &ticket, set, &by)
            .await
            .unwrap_or(ticket)
    } else {
        ticket
    };
    let mut messages = Vec::new();
    for r in &replies {
        let v = &r.values;
        let (who, name) = match text(v, "role").as_deref() {
            Some("customer") => ("you", text(v, "author").unwrap_or_default()),
            Some("agent") => {
                let email = text(v, "authorEmail").unwrap_or_default();
                ("team", help::public_name(records, &email).await?)
            }
            _ => continue,
        };
        let body = text(v, "body").filter(|b| b != "(attachment)");
        messages.push(
            json!({ "id": r.id, "who": who, "name": name, "body": body, "html": text(v, "bodyHtml"), "files": rules::files_of(v), "at": r.created_at }),
        );
    }
    let status = text(&ticket.values, "status").unwrap_or_default();
    let rating = number(&ticket.values, "rating");
    let mut out = line_of(&ticket);
    out["messages"] = json!(messages);
    out["mayReply"] = json!(customer_may_reply(&ticket, &s).is_ok());
    out["done"] = json!(rules::is_done(&status));
    out["rating"] = json!(rating);
    Ok(out)
}

/// The ticket `id` if this link opens it.
async fn reach(ctx: &PageCtx, id: &str) -> ApiResult<RecordView> {
    let ticket = live(&ctx.records, &ctx.org, "tickets", id).await?;
    let theirs = if ctx.link.kind == ONE {
        ticket.id == ctx.link.subject
    } else {
        text(&ticket.values, "email").is_some_and(|e| e.eq_ignore_ascii_case(&ctx.link.subject))
    };
    if theirs {
        Ok(ticket)
    } else {
        Err(ApiError::not_found("Ticket not found"))
    }
}

/// Settings may take the pages back; links already sent stop then.
async fn offered(ctx: &PageCtx) -> ApiResult<()> {
    if settings(&ctx.records, &ctx.org).await?.offers("tickets") {
        Ok(())
    } else {
        Err(ApiError::not_found("This page is not open any more."))
    }
}

async fn show(ctx: PageCtx) -> ApiResult<Value> {
    offered(&ctx).await?;
    if ctx.link.kind == ONE {
        let ticket = reach(&ctx, &ctx.link.subject).await?;
        return Ok(json!({ "ticket": conversation(&ctx.records, &ctx.org, ticket).await? }));
    }
    let rows = of_address(&ctx.records, &ctx.org, &ctx.link.subject).await?;
    Ok(json!({
        "email": ctx.link.subject, "tickets": rows.iter().map(line_of).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum Ask {
    Open {
        ticket: String,
    },
    Reply {
        ticket: String,
        body: String,
    },
    Rate {
        ticket: String,
        rating: f64,
        #[serde(default)]
        comment: String,
    },
    New {
        subject: String,
        message: String,
    },
}

async fn submit(ctx: PageCtx, body: Value) -> ApiResult<Value> {
    offered(&ctx).await?;
    let ask: Ask = serde_json::from_value(body)
        .map_err(|_| ApiError::bad_request("This page cannot do that."))?;
    let (records, org) = (&ctx.records, ctx.org.as_str());
    let ticket = match ask {
        Ask::Open { ticket } => reach(&ctx, &ticket).await?,
        Ask::Reply { ticket, body } => {
            let t = reach(&ctx, &ticket).await?;
            let v = &t.values;
            let email = text(v, "email").unwrap_or_else(|| help::VISITOR.into());
            let author = text(v, "customer").unwrap_or_else(|| email.clone());
            add_reply(
                records,
                org,
                &t,
                "customer",
                author.as_str().into(),
                &body.as_str().into(),
                &[],
                &email,
            )
            .await?
        }
        Ask::Rate {
            ticket,
            rating,
            comment,
        } => {
            let t = reach(&ctx, &ticket).await?;
            let by = text(&t.values, "email").unwrap_or_else(|| help::VISITOR.into());
            rate(records, org, &t.id, rating, &comment, &by).await?
        }
        Ask::New { subject, message } => {
            if ctx.link.kind != LIST {
                return Err(ApiError::bad_request("This page cannot do that."));
            }
            start(records, org, &ctx.link.subject, &subject, message).await?
        }
    };
    Ok(json!({ "ticket": conversation(records, org, ticket).await? }))
}

async fn start(
    records: &Records,
    org: &str,
    email: &str,
    subject: &str,
    message: String,
) -> ApiResult<RecordView> {
    if message.trim().chars().count() > 10_000 {
        return Err(field_error("description", "Use at most 10000 characters"));
    }
    let hour_ago = DateTime::from_millis(now_ms() - 3_600_000);
    let lately = records
        .coll("tickets")
        .count_documents(
            doc! { "orgId": org, "values.email": email, "createdAt": { "$gt": hour_ago } },
        )
        .await?;
    if lately >= NEW_PER_HOUR {
        return Err(refuse(
            "You opened many tickets in the last hour. Please answer in one of them.",
        ));
    }
    // The name of their last ticket, so they need not type it again.
    let name = of_address(records, org, email)
        .await?
        .iter()
        .find_map(|t| text(&t.values, "customer"))
        .unwrap_or_default();
    let input = TicketInput {
        subject: subject.to_owned(),
        customer: name,
        email: email.to_owned(),
        channel: Some("web-form".into()),
        description: message,
        ..TicketInput::default()
    };
    let ticket = open_ticket(records, org, &input, email).await?;
    acknowledge(records, org, &ticket, email).await?;
    Ok(ticket)
}

pub fn pages() -> Vec<PublicPage> {
    [LIST, ONE]
        .into_iter()
        .map(|kind| PublicPage::new(kind, show).on_submit(submit))
        .collect()
}

// ---------- asking for the list ----------

#[derive(Deserialize, Default)]
#[serde(default)]
struct AskLink {
    email: String,
}

/// The same answer whether the address has tickets or not: the page never says who is a customer.
const ASKED: &str =
    "If there are tickets for this address, we sent a link to them. It works for 7 days.";

/// Emails `email` a link to its tickets, when it has any and did not get one a moment ago.
async fn send_list(records: &Records, org: &str, email: &str) -> ApiResult<()> {
    if of_address(records, org, email).await?.is_empty() {
        return Ok(());
    }
    let before = records.links().list(org, Some(LIST), Some(email)).await?;
    let last = before.first().and_then(|l| parse_ms(&l.created_at));
    if last.is_some_and(|at| now_ms() - at < AGAIN_MS) {
        return Ok(());
    }
    let new = NewLink::new(LIST, email, email).expires_in(LIST_VALID);
    let url = records.links().create(org, new).await?.url;
    let message = json!({
        "subject": "Your support tickets", "kind": "update", "channel": "email", "to": email,
        "body": format!(
            "Here are all your tickets with us: {}\n\nThe link works for 7 days. Do not share it: who has it can read your tickets. If you did not ask for it, ignore this email.",
            url.unwrap_or_default()
        ),
    });
    queue(records, org, message, email).await?;
    Ok(())
}

async fn link_route(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(form): Json<Form<AskLink>>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    help::offered(&state, &headers, &org, "tickets", "help-form", help::FORMS).await?;
    let email = help::sender(&form.input.email)?;
    if email == help::VISITOR {
        return Err(field_error("email", "Enter your email"));
    }
    if form.website.trim().is_empty() {
        send_list(&state.records, &org, &email).await?;
    }
    Ok(thanks(ASKED, None))
}

pub fn public_router() -> Router<AppState> {
    Router::new().route("/public/o/{org}/support/tickets/link", post(link_route))
}
