//! The Communications portal (communications.dashapp.cloud). The definition (`../portal.json`) holds the records:
//! messages, templates and fragments, mail preferences, mailboxes, Slack, OTP logs, calls and the sending rules.
//! This crate adds the routes and MCP tools that work across them: rendering and sending templates, the logs with
//! retry and clean-up, the dashboards, mail preferences with their public page, ready-made templates, the AI writer,
//! OTP analytics and the calls dashboard. Sending itself stays with Integrations: a message saved as `queued` is
//! what it sends, so every message obeys the mail preferences and the sending rules on its way to `queued`. Notices
//! the other portals publish become emails here too (`notices`).

mod asks;
mod call_words;
#[cfg(test)]
mod call_words_tests;
mod campaigns;
#[cfg(test)]
mod campaigns_tests;
mod catalogue;
mod compose;
#[cfg(test)]
mod compose_tests;
mod connected;
mod design;
#[cfg(test)]
mod design_tests;
mod desk;
#[cfg(test)]
mod desk_tests;
mod domains;
#[cfg(test)]
mod domains_tests;
mod envelope;
mod inbound;
#[cfg(test)]
mod inbound_tests;
mod library;
mod logs;
mod mailboxes;
#[cfg(test)]
mod mailboxes_tests;
mod mcp;
mod mjml;
mod notices;
#[cfg(test)]
mod notices_tests;
mod otp;
#[cfg(test)]
mod otp_tests;
mod outbox;
mod own_mailboxes;
#[cfg(test)]
mod own_mailboxes_tests;
mod phones;
mod preferences;
mod ready;
mod roster;
mod routes;
mod rules;
mod safety;
#[cfg(test)]
mod safety_tests;
mod scenarios;
mod secrets;
#[cfg(test)]
mod secrets_tests;
mod slack;
#[cfg(test)]
mod slack_tests;
#[cfg(test)]
mod tests;
mod traffic;
mod versions;
mod warmup;
mod whatsapp;
mod whatsapp_routes;
#[cfg(test)]
mod whatsapp_tests;
mod workflow;

use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension, WriteKind};
use portal_engine::records::{Actor, Records};
use portal_engine::schedule::{self, Schedule};
use serde_json::{Map, Value, json};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// Templates show pictures and calls play recordings from other hosts; nothing else may load from outside.
const CSP: &str = "default-src 'self'; img-src 'self' data: https:; media-src 'self' https:; style-src 'self' 'unsafe-inline'; \
font-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'";

/// This portal's own events about its messages.
const OWN_MESSAGES: [&str; 3] = [
    "communications.messages.created",
    "communications.messages.updated",
    "communications.messages.deleted",
];

pub struct Communications;

impl Extension for Communications {
    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::router()
            .merge(connected::router())
            .merge(versions::router())
            .merge(domains::router())
            .merge(own_mailboxes::router())
            .merge(call_words::router())
            .merge(warmup::routes::router())
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        envelope::public_router()
    }

    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            asks::ensure(records).await?;
            scenarios::ensure(records).await?;
            phones::ensure(records).await?;
            versions::ensure(records).await?;
            domains::ensure(records).await?;
            envelope::ensure_indexes(records).await?;
            roster::ensure_indexes(records).await?;
            secrets::ensure(records).await?;
            warmup::ensure(records).await
        })
    }

    fn bindings(&self) -> Vec<String> {
        notices::EVENTS
            .iter()
            .chain(&notices::LETTERS.map(|(_, event)| event))
            .chain(&[asks::ANSWER])
            .chain(&whatsapp::EVENTS)
            .chain(&scenarios::EVENTS)
            .chain(&phones::EVENTS)
            .chain(&mailboxes::EVENTS)
            .chain(&otp::EVENTS)
            .chain(&safety::EVENTS)
            .chain(&OWN_MESSAGES)
            .map(|e| (*e).to_owned())
            .collect()
    }

    /// Whoever queues a message (a person, another portal's campaign, a retry), the sending rules hold: see
    /// [`outbox::prepare`]. A fragment that templates still use cannot be deleted.
    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move {
            match (draft.module.as_str(), draft.kind) {
                ("messages" | "slack-messages", WriteKind::Update)
                    if outbox::comes_again(draft) =>
                {
                    draft.values = draft
                        .current
                        .as_ref()
                        .map(|c| c.values.clone())
                        .unwrap_or_default();
                    Ok(())
                }
                ("slack-messages", WriteKind::Update)
                    if draft
                        .current
                        .as_ref()
                        .is_some_and(|c| slack::is_gone(&c.values)) =>
                {
                    draft.values = draft
                        .current
                        .as_ref()
                        .map(|c| c.values.clone())
                        .unwrap_or_default();
                    Ok(())
                }
                ("messages", WriteKind::Create | WriteKind::Update) => {
                    own_mailboxes::guard(draft)?;
                    outbox::leave_out_foreign_parts(draft);
                    let was = draft.current.as_ref().map(|c| &c.values);
                    outbox::prepare(records, &draft.org, was, &mut draft.values).await
                }
                ("otp-logs", WriteKind::Update) => {
                    if let Some(was) = &draft.current {
                        otp::keep(&was.values, &mut draft.values);
                    }
                    Ok(())
                }
                ("templates", WriteKind::Create | WriteKind::Update) => {
                    let was = draft.current.as_ref().map(|c| &c.values);
                    mjml::prepare(was, &mut draft.values)?;
                    design::prepare(was, &mut draft.values)?;
                    if let Some(now) = &draft.current {
                        let who = draft.actor.as_str();
                        versions::keep_once(records, &draft.org, now, &draft.values, who).await?;
                    }
                    Ok(())
                }
                ("fragments", WriteKind::Delete) => {
                    let id = draft.current.as_ref().map_or("", |c| c.id.as_str());
                    match library::users_of(records, &draft.org, id).await? {
                        0 => Ok(()),
                        n => Err(routes::refuse(format!(
                            "{n} {} this fragment. Connect them to another one first.",
                            if n == 1 {
                                "template uses"
                            } else {
                                "templates use"
                            }
                        ))),
                    }
                }
                _ => Ok(()),
            }
        })
    }

    /// What Integrations reports about a call becomes a line of the call's event log, a notice of another portal an
    /// email, a request for a code a row of the OTP log, and a template the provider dropped leaves the list. What
    /// happens in the other portals starts the WhatsApp scenarios. The portal hears about its own messages too: the
    /// text of a secret one is handed to Integrations then. Answers to what a person asked a provider are kept for them, and
    /// Support's rule of each mailbox.
    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let done = if ev.kind.starts_with("integrations.deliveries.") {
                call_event(records, ev).await
            } else if ev.kind == inbound::EVENT {
                inbound::heard(records, ev).await
            } else if ev.kind == workflow::EVENT {
                workflow::heard(records, ev).await
            } else if OWN_MESSAGES.contains(&ev.kind.as_str()) && ev.source == "communications" {
                otp::own_code(records, ev).await.map_err(|e| e.message)?;
                secrets::heard(records, ev).await
            } else if whatsapp::EVENTS.contains(&ev.kind.as_str()) {
                whatsapp::heard(records, ev).await.map_err(|e| e.message)?;
                if ev.kind == catalogue::DELETED {
                    catalogue::forget(records, ev).await
                } else {
                    ready::heard(records, ev).await
                }
            } else if mailboxes::EVENTS.contains(&ev.kind.as_str()) {
                mailboxes::heard(records, ev).await
            } else if safety::is_safety(ev) {
                safety::heard(records, ev).await
            } else if asks::is_answer(ev) {
                asks::heard(records, ev).await
            } else if otp::is_mine(ev) {
                otp::heard(records, ev).await
            } else if notices::is_letter(ev) {
                notices::letter(records, ev).await
            } else if notices::EVENTS.contains(&ev.kind.as_str()) {
                notices::handle(records, ev).await
            } else {
                Ok(())
            };
            done.map_err(|e| e.message)?;
            if scenarios::EVENTS.contains(&ev.kind.as_str()) {
                scenarios::handle(records, ev)
                    .await
                    .map_err(|e| e.message)?;
            }
            if phones::EVENTS.contains(&ev.kind.as_str()) {
                phones::heard(records, ev).await.map_err(|e| e.message)?;
            }
            secrets::mark(records, ev).await.map_err(|e| e.message)
        })
    }

    fn csp(&self) -> Option<&'static str> {
        Some(CSP)
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<portal_engine::mcp::McpTool> {
        let mut tools = mcp::tools();
        tools.extend(warmup::tools::tools());
        tools
    }

    /// Scheduled messages go at their moment, messages on hold as soon as their channel runs and has room. The texts
    /// of secret messages that are no longer needed are erased. Running campaigns write their next batch.
    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let campaigns = Schedule::every(
            "communications.campaigns",
            Duration::from_secs(60),
            |records| async move {
                for org in schedule::orgs(&records).await? {
                    campaigns::round(&records, &org)
                        .await
                        .map_err(|e| e.message)?;
                }
                Ok(())
            },
        );
        let held = Schedule::every(
            "communications.release-held",
            Duration::from_secs(60),
            |records| async move {
                for org in schedule::orgs(&records).await? {
                    outbox::release_due(&records, &org)
                        .await
                        .map_err(|e| e.message)?;
                    outbox::release(&records, &org)
                        .await
                        .map_err(|e| e.message)?;
                }
                secrets::sweep(&records).await.map_err(|e| e.message)?;
                secrets::hide_old_when_due(&records)
                    .await
                    .map_err(|e| e.message)
            },
        );
        let workspaces = Schedule::every(
            "communications.slack",
            Duration::from_secs(600),
            |records| async move { slack::sweep(&records).await.map_err(|e| e.message) },
        )
        .lease(Duration::from_secs(1800));
        vec![
            held,
            campaigns,
            workspaces,
            warmup::schedule(),
            domains::schedule(),
            call_words::schedule(),
        ]
    }

    /// Calls ask Integrations for the text of a recording.
    fn lookups(&self) -> bool {
        true
    }

    fn ai_prompts(&self) -> Vec<portal_engine::ai::PromptDef> {
        let mut all = library::prompts();
        all.extend(warmup::prompts());
        all.extend(call_words::prompts());
        all
    }

    fn public_pages(self: Arc<Self>) -> Vec<portal_engine::links::PublicPage> {
        vec![preferences::public_page()]
    }
}

async fn call_event(records: &Records, ev: &Envelope) -> ApiResult<()> {
    let empty = Map::new();
    let values = ev.data["values"].as_object().unwrap_or(&empty);
    let Some((message, kind, level)) = traffic::call_event(values) else {
        return Ok(());
    };
    let id = ev.data["id"].as_str().unwrap_or_default();
    let delivery = format!("integrations.deliveries:{id}");
    let Some(call) = records
        .find_by_source(&ev.org_id, "calls", &delivery)
        .await?
    else {
        return Ok(());
    };
    let call = traffic::follow(records, &ev.org_id, call, values).await?;
    let mut lines = vec![(traffic::step(values), message, kind, level)];
    if !rules::text(values, "recordingUrl").is_empty() {
        let ready = "The recording is ready".to_owned();
        lines.push(("recorded".into(), ready, "recording", "info"));
    }
    for (step, message, kind, level) in lines {
        // One line per step, however often the event is delivered.
        let source = format!("{delivery}:{step}");
        if records
            .find_by_source(&ev.org_id, "call-events", &source)
            .await?
            .is_some()
        {
            continue;
        }
        let line = json!({
            "message": message, "call": call.id, "kind": kind, "level": level, "provider": rules::text(values, "provider"),
            "data": Value::Object(values.clone()).to_string().chars().take(routes::BODY_MAX).collect::<String>(),
        });
        let line = line.as_object().cloned().unwrap_or_default();
        let actor = Actor::person("integrations@communications");
        records
            .create(&ev.org_id, "call-events", &line, Some(source), &actor)
            .await?;
    }
    Ok(())
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Communications)))
}
