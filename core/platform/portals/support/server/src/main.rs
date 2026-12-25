//! The Support portal (support.dashapp.cloud): tickets with their reply threads and response times, callback
//! requests, live chat, FAQs and the questions people ask, learnings and their insights, reported problems, mail
//! automation and alerts. The definition (`../portal.json`) holds the records; this crate adds the steps a plain
//! save cannot do (numbering, response times, status moves, threads, transcripts, alerts and the checks the pages
//! show), finishes the tickets that the website's contact form and the AI assistant open, and takes the emails of the
//! inboxes connected in Integrations.

mod alerts;
#[cfg(test)]
mod answer_tests;
mod approvals;
mod ask;
mod audience;
mod canned;
mod chat_clock;
mod chat_desk;
mod comments;
mod customers;
mod dashboard;
#[cfg(test)]
mod dashboard_tests;
#[cfg(test)]
mod desk_tests;
mod escalate;
mod feed;
#[cfg(test)]
mod feed_tests;
#[cfg(test)]
mod file_tests;
mod help;
mod hours;
mod inbox;
#[cfg(test)]
mod inbox_tests;
mod learn;
mod learn_mcp;
#[cfg(test)]
mod learn_tests;
mod mail_in;
mod mail_rules;
mod mcp;
mod me;
#[cfg(test)]
mod me_tests;
#[cfg(test)]
mod more_tests;
mod my_tickets;
#[cfg(test)]
mod new_tests;
mod orders;
mod overdue;
mod payments;
mod playbook;
mod playlists;
mod probe;
mod progress;
mod promises;
mod rating;
mod rich;
mod routes;
mod rules;
mod slack;
mod sos;
mod subtitles;
#[cfg(test)]
mod subtitles_tests;
mod suggest;
mod sums;
mod table;
mod team;
#[cfg(test)]
mod tests;
mod transcripts;
mod uploads;
mod versions;
#[cfg(test)]
mod versions_tests;
mod video;
#[cfg(test)]
mod video_tests;
mod visitor_chat;
mod visitor_live;
#[cfg(test)]
mod visitor_live_tests;

use portal_engine::ai::PromptDef;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension, WriteKind};
use portal_engine::links::PublicPage;
use portal_engine::mcp::McpTool;
use portal_engine::reactions::source_ref;
use portal_engine::records::{Actor, Records};
use portal_engine::schedule::Schedule;
use serde_json::{Map, Value, json};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub struct Support;

const CSP: &str = "default-src 'self'; img-src 'self' data:; media-src 'self' https:; style-src 'self' 'unsafe-inline'; \
font-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'";

/// Who the extension's own writes are recorded as.
pub const SYSTEM: &str = "support@events";

/// Answers of the AI portal to questions its assistant handed over.
const HANDOVER_ANSWERED: &str = "ai.assistant-handovers.updated";

/// A website message, or a question the AI assistant handed over, became a ticket through a reaction: number it, set
/// its response time and put the message in its thread.
async fn finish_ticket(records: &Records, ev: &Envelope) -> Result<(), String> {
    let Some(source) = source_ref(ev) else {
        return Ok(());
    };
    let Some(ticket) = records
        .find_by_source(&ev.org_id, "tickets", &source)
        .await
        .map_err(|e| e.message)?
    else {
        return Ok(());
    };
    if ticket.deleted_at.is_some() || rules::text(&ticket.values, "ticketNo").is_some() {
        return Ok(());
    }
    let v = &ticket.values;
    let first = routes::FirstMessage {
        author: rules::text(v, "customer")
            .or_else(|| rules::text(v, "email"))
            .unwrap_or_else(|| "Customer".into()),
        author_email: rules::text(v, "email").unwrap_or_default(),
        role: "customer",
        body: rules::text(v, "description").unwrap_or_default(),
        html: String::new(),
        attachments: Value::Array(Vec::new()),
    };
    let made = routes::start_ticket(records, &ev.org_id, ticket, Some(first), SYSTEM)
        .await
        .map_err(|e| e.message)?;
    routes::acknowledge(records, &ev.org_id, &made, SYSTEM)
        .await
        .map_err(|e| e.message)
}

/// A question from the contact page of the shop, which the shop itself does not keep.
const SHOP_QUESTION: &str = "ecomm.questions.created";

/// Opens the ticket of a shop question, once.
async fn shop_question(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let Some(source) = source_ref(ev) else {
        return Ok(());
    };
    let known = records.find_by_source(&ev.org_id, "tickets", &source);
    if known.await?.is_some() {
        return Ok(());
    }
    let v = &ev.data["values"];
    let ticket = routes::obj(json!({
        "subject": v["subject"], "customer": v["name"], "email": v["email"], "phone": v["phone"], "description": v["message"],
        "channel": "web-form", "category": if v["topic"] == "payment" { "billing" } else { "question" },
        "priority": "medium", "status": "open",
    }));
    let by = Actor::person(SYSTEM);
    records
        .create(&ev.org_id, "tickets", &ticket, Some(source), &by)
        .await?;
    Ok(())
}

/// Somebody answered a handed over question in the AI portal: its ticket says so, once, so that nobody answers again.
async fn handover_answered(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let v = &ev.data["values"];
    let answer = v["answer"].as_str().unwrap_or_default().trim();
    if v["status"] != "answered" || answer.is_empty() {
        return Ok(());
    }
    let source = source_ref(ev).unwrap_or_default();
    let found = records.find_by_source(&ev.org_id, "tickets", &source);
    let Some(ticket) = found.await? else {
        return Ok(());
    };
    let by = v["answeredBy"].as_str().unwrap_or("An admin");
    let line = format!("{by} answered this in the AI portal:\n\n{answer}");
    let line: String = line.chars().take(mail_in::LONGEST).collect();
    let said = routes::replies_of(records, &ev.org_id, &ticket.id).await?;
    if said
        .iter()
        .any(|r| rules::text(&r.values, "body").as_deref() == Some(&line))
    {
        return Ok(());
    }
    routes::system_note(records, &ev.org_id, &ticket.id, line, SYSTEM).await
}

/// Communications could not send one of our messages: the ticket's conversation says so.
async fn message_result(records: &Records, ev: &Envelope) -> Result<(), String> {
    let values = &ev.data["values"];
    if !matches!(values["status"].as_str(), Some("failed" | "skipped")) {
        return Ok(());
    }
    let Some(id) = ev.data["source"]
        .as_str()
        .and_then(|s| s.strip_prefix("support.outbox:"))
    else {
        return Ok(());
    };
    let why = values["error"]
        .as_str()
        .filter(|w| !w.trim().is_empty())
        .unwrap_or("no reason was given");
    routes::note_not_sent(records, &ev.org_id, id, why, SYSTEM)
        .await
        .map_err(|e| e.message)
}

/// A topic that learnings are filed under stays.
async fn check_topic_unused(records: &Records, org: &str, topic: &str) -> ApiResult<()> {
    let mut of_topic = Map::new();
    of_topic.insert("topic".into(), Value::from(topic));
    match records.all(org, "learnings", &of_topic).await?.len() {
        0 => Ok(()),
        1 => Err(routes::refuse(
            "1 learning uses this topic. Move it to another topic first.",
        )),
        n => Err(routes::refuse(format!(
            "{n} learnings use this topic. Move them to another topic first."
        ))),
    }
}

impl Extension for Support {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            visitor_chat::init(records).await?;
            uploads::init(records).await?;
            sums::init(records).await?;
            orders::init(records).await?;
            video::init(records).await?;
            canned::init(records).await?;
            overdue::init(records).await?;
            feed::init(records).await?;
            subtitles::init(records).await?;
            progress::init(records).await?;
            team::init(records).await?;
            slack::LINE
                .ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            inbox::init(records).await
        })
    }

    fn bindings(&self) -> Vec<String> {
        let mut all = payments::EVENTS.map(str::to_owned).to_vec();
        let more = [
            orders::DELETED,
            inbox::EVENT,
            inbox::HEALTH,
            HANDOVER_ANSWERED,
            SHOP_QUESTION,
            approvals::ANSWERED,
            alerts::SURVEY,
            portal_engine::asks::HEARD,
        ];
        all.extend(more.map(str::to_owned));
        all.extend(alerts::NEWS.map(str::to_owned));
        all
    }

    /// Learnings play videos from wherever the organization keeps them; everything else stays as strict as the
    /// engine's own policy.
    fn csp(&self) -> Option<&'static str> {
        Some(CSP)
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move {
            match (draft.module.as_str(), draft.kind) {
                ("mailboxes", WriteKind::Create | WriteKind::Update) => inbox::keep_choice(draft),
                ("learning-topics", WriteKind::Delete) => {
                    let id = draft.current.as_ref().map_or("", |c| c.id.as_str());
                    check_topic_unused(records, &draft.org, id).await
                }
                ("faqs", WriteKind::Create | WriteKind::Update) => {
                    let wrong = rules::check_faq(draft.text("question"), draft.text("answer"));
                    if wrong.is_empty() {
                        Ok(())
                    } else {
                        Err(ApiError::invalid(wrong))
                    }
                }
                ("alert-rules", WriteKind::Create | WriteKind::Update) => {
                    match alerts::check_destination(
                        draft.text("channel"),
                        draft.text("destination"),
                    ) {
                        Some(why) => Err(routes::field_error("destination", why)),
                        None => Ok(()),
                    }
                }
                _ => Ok(()),
            }
        })
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            match ev.kind.as_str() {
                "website.submissions.created" | "ai.assistant-handovers.created" => {
                    finish_ticket(records, ev).await
                }
                SHOP_QUESTION => {
                    shop_question(records, ev).await.map_err(|e| e.message)?;
                    finish_ticket(records, ev).await
                }
                HANDOVER_ANSWERED => handover_answered(records, ev).await.map_err(|e| e.message),
                approvals::ANSWERED => approvals::answered(records, ev)
                    .await
                    .map_err(|e| e.message),
                alerts::SURVEY => alerts::survey(records, ev).await.map_err(|e| e.message),
                portal_engine::asks::HEARD => slack::LINE.heard(records, ev).await,
                kind if kind.starts_with("bookings.")
                    || kind == alerts::PARTNER
                    || kind == alerts::APPLICATION =>
                {
                    alerts::news(records, ev).await.map_err(|e| e.message)
                }
                inbox::EVENT => inbox::arrived(records, ev).await.map_err(|e| e.message),
                inbox::HEALTH => inbox::health(records, ev).await.map_err(|e| e.message),
                "communications.messages.created" | "communications.messages.updated" => {
                    message_result(records, ev).await
                }
                kind if payments::EVENTS.contains(&kind) => {
                    if kind.starts_with("ecomm.orders.") {
                        orders::heard(records, ev).await.map_err(|e| e.message)?;
                    }
                    payments::take(records, ev).await.map_err(|e| e.message)
                }
                orders::DELETED => orders::heard(records, ev).await.map_err(|e| e.message),
                _ => Ok(()),
            }
        })
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![
            Schedule::every(
                inbox::SCHEDULE,
                Duration::from_secs(15),
                |records| async move { inbox::sweep(&records).await.map_err(|e| e.message) },
            ),
            Schedule::every(
                overdue::SCHEDULE,
                Duration::from_secs(3600),
                |records| async move { overdue::sweep(&records).await },
            ),
            Schedule::every(
                chat_clock::SCHEDULE,
                Duration::from_secs(15),
                |records| async move { chat_clock::sweep(&records).await },
            ),
        ]
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::router(self)
            .merge(table::router())
            .merge(transcripts::router())
            .merge(ask::router())
            .merge(approvals::router())
            .merge(playbook::router())
            .merge(canned::router())
            .merge(suggest::router())
            .merge(escalate::router())
            .merge(chat_desk::router())
            .merge(comments::router())
            .merge(team::router())
            .merge(rating::router())
            .merge(customers::router())
            .merge(dashboard::router())
            .merge(subtitles::router())
            .merge(mail_rules::router())
            .merge(payments::router())
            .merge(sos::router())
            .merge(alerts::router())
            .merge(visitor_chat::router())
            .merge(video::router())
            .merge(learn::router())
            .merge(playlists::router())
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        help::router()
            .merge(mail_rules::public_router())
            .merge(my_tickets::public_router())
            .merge(sos::public_router())
            .merge(uploads::public_router())
            .merge(feed::public_router())
            .merge(visitor_chat::public_router())
            .merge(me::router())
    }

    fn public_uploads(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        me::uploads_router()
    }

    /// The customers of the organization's apps are known here, for `me.rs`.
    fn customers(&self) -> bool {
        true
    }

    fn public_pages(self: Arc<Self>) -> Vec<PublicPage> {
        let mut all = my_tickets::pages();
        all.push(rating::page());
        all
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        let mut all = ask::prompts();
        all.extend(subtitles::prompts());
        all.extend(playbook::prompts());
        all.extend(suggest::prompts());
        all
    }

    /// A speech service can write the first subtitles of a learning.
    fn lookups(&self) -> bool {
        true
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        mcp::tools()
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Support)))
}
