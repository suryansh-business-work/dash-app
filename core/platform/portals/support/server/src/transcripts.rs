//! The conversation of a ticket or a chat as a file (plain text or Word) and as an email to someone. Internal notes
//! never leave the team.

use crate::routes::{
    chat_lines, field_error, label_of, live, messages_of, number_of, person, queue, replies_of,
};
use crate::rules::{self, TranscriptLine, text};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use portal_engine::docx;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::pdf::{Block, Kind, Run};
use portal_engine::records::Records;
use portal_engine::values::is_email;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/support/tickets/{id}/transcript", get(ticket_file))
        .route(
            "/o/{org}/support/tickets/{id}/transcript/email",
            post(ticket_email),
        )
        .route("/o/{org}/support/chats/{id}/transcript", get(chat_file))
        .route(
            "/o/{org}/support/chats/{id}/transcript/email",
            post(chat_email),
        )
}

/// What a transcript is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    Ticket,
    Chat,
}

pub struct Transcript {
    title: &'static str,
    /// `ST-1A2B3C` or `CH-1A2B3C`.
    pub no: String,
    /// The customer's own address, when there is one.
    email: Option<String>,
    header: Vec<(String, String)>,
    lines: Vec<TranscriptLine>,
}

/// A paragraph with a bold start.
fn led(start: String, text: String) -> Block {
    let run = |text, bold| Run { text, bold };
    Block {
        kind: Kind::Text,
        runs: vec![run(start, true), run(text, false)],
    }
}

impl Transcript {
    pub fn text(&self) -> String {
        rules::transcript_text(self.title, &self.header, &self.lines)
    }

    fn word(&self) -> Vec<u8> {
        let head = self
            .header
            .iter()
            .map(|(l, v)| led(format!("{l}: "), v.clone()));
        let lines = self
            .lines
            .iter()
            .map(|l| led(format!("{} ({})", l.who, l.when), format!("\n{}", l.body)));
        docx::word_file(self.title, &head.chain(lines).collect::<Vec<_>>())
    }
}

pub async fn read(records: &Records, org: &str, about: About, id: &str) -> ApiResult<Transcript> {
    match about {
        About::Ticket => {
            let ticket = live(records, org, "tickets", id).await?;
            let v = &ticket.values;
            let no = number_of(&ticket);
            let customer = text(v, "customer").unwrap_or_else(|| "Customer".into());
            let lines = replies_of(records, org, id)
                .await?
                .into_iter()
                .filter(|r| text(&r.values, "role").as_deref() != Some("note"))
                .map(|r| TranscriptLine {
                    who: match text(&r.values, "role").as_deref() {
                        Some("customer") => customer.clone(),
                        Some("system") => "System".into(),
                        _ => text(&r.values, "author").unwrap_or_else(|| "Support".into()),
                    },
                    when: r.created_at.clone(),
                    body: rules::said(
                        &text(&r.values, "body").unwrap_or_default(),
                        rules::files_of(&r.values),
                    ),
                })
                .collect();
            let status = text(v, "status").unwrap_or_default();
            let mut header = vec![
                ("Ticket".to_owned(), no.clone()),
                ("Subject".to_owned(), text(v, "subject").unwrap_or_default()),
                ("Status".to_owned(), label_of(&status).to_owned()),
                ("Customer".to_owned(), customer),
            ];
            let email = text(v, "email");
            if let Some(e) = &email {
                header.push(("Email".into(), e.clone()));
            }
            Ok(Transcript {
                title: "Support ticket transcript",
                no,
                email,
                header,
                lines,
            })
        }
        About::Chat => {
            let chat = live(records, org, "chats", id).await?;
            let messages = messages_of(records, org, id).await?;
            let (visitor, lines) = chat_lines(&chat, &messages);
            let no =
                text(&chat.values, "chatNo").unwrap_or_else(|| rules::ticket_no("CH", &chat.id));
            Ok(Transcript {
                title: "Support chat transcript",
                header: vec![
                    ("Chat".to_owned(), no.clone()),
                    ("Visitor".to_owned(), visitor),
                    (
                        "Status".to_owned(),
                        text(&chat.values, "status").unwrap_or_default(),
                    ),
                ],
                no,
                email: text(&chat.values, "email"),
                lines,
            })
        }
    }
}

/// Emails a transcript to `to`, or to the customer when `to` is empty; the address it went to.
pub async fn send(
    records: &Records,
    org: &str,
    about: About,
    id: &str,
    to: &str,
    by: &str,
) -> ApiResult<String> {
    let t = read(records, org, about, id).await?;
    let to = match to.trim() {
        "" => t
            .email
            .clone()
            .ok_or_else(|| field_error("to", "Enter an email address"))?,
        typed => typed.to_owned(),
    };
    if !is_email(&to) {
        return Err(field_error("to", "Enter a valid email"));
    }
    let mut v = json!({
        "subject": format!("Your conversation with support [{}]", t.no), "kind": "transcript", "channel": "email",
        "to": to, "ticketNo": t.no, "body": t.text(),
    });
    if about == About::Ticket {
        v["ticket"] = json!(id);
    }
    queue(records, org, v, by).await?;
    Ok(to)
}

async fn file(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    about: About,
    id: &str,
    format: &str,
) -> ApiResult<Response> {
    person(state, headers, org).await?;
    let t = read(&state.records, org, about, id).await?;
    let (mime, extension, bytes) = match format {
        "" | "txt" => ("text/plain; charset=utf-8", "txt", t.text().into_bytes()),
        "docx" => (docx::MIME, "docx", t.word()),
        _ => return Err(ApiError::bad_request("format must be txt or docx.")),
    };
    Ok((
        [
            (header::CONTENT_TYPE, mime.to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"support-{}.{extension}\"", t.no),
            ),
        ],
        bytes,
    )
        .into_response())
}

type Q = Query<HashMap<String, String>>;

fn format_of(q: &Q) -> &str {
    q.get("format").map_or("", String::as_str)
}

async fn ticket_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    q: Q,
) -> ApiResult<Response> {
    file(&state, &headers, &org, About::Ticket, &id, format_of(&q)).await
}

async fn chat_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    q: Q,
) -> ApiResult<Response> {
    file(&state, &headers, &org, About::Chat, &id, format_of(&q)).await
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ToInput {
    to: String,
}

async fn email(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
    about: About,
    id: &str,
    to: &str,
) -> ApiResult<Json<Value>> {
    let (by, _) = person(state, headers, org).await?;
    let to = send(&state.records, org, about, id, to, &by).await?;
    Ok(Json(json!({ "to": to })))
}

async fn ticket_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ToInput>,
) -> ApiResult<Json<Value>> {
    email(&state, &headers, &org, About::Ticket, &id, &input.to).await
}

async fn chat_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(input): Json<ToInput>,
) -> ApiResult<Json<Value>> {
    email(&state, &headers, &org, About::Chat, &id, &input.to).await
}
