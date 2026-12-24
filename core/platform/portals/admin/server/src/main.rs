//! The Admin portal (admin.dashapp.cloud). The definition (`../portal.json`) holds the records; this crate adds what
//! a module page cannot do on its own: the people of the organization with their profiles, access and history, the
//! roles' permission matrix, deciding approval requests, the settings records (branding, app settings) with their
//! rules, the category tree's levels and cascade delete, the zones a place serves, the badges people hold, the public
//! list of plans, the people who wait for a place to open, who was here on which day and who is here now (the live board), the points of an account, what
//! a person paid (told by Finance), the people
//! of partner companies, approval requests of other portals and the changes of access they ask for, the identity
//! documents people send and their review, email validation (DNS and SMTP checks, kept as a log), and team chat with
//! audio and video calls between the people of the organization.

mod access;
mod access_requests;
mod activity;
mod addresses;
mod approvals;
mod awards;
mod brand;
mod call_records;
mod calls;
mod categories;
mod chat;
mod chat_emoji;
mod chat_files;
mod chat_links;
mod chat_me;
mod chat_tools;
mod code_channels;
mod contact;
mod email;
mod email_reports;
mod export;
mod health;
mod identity;
mod intake;
mod live;
mod locations;
mod mails;
mod onboarding;
mod partners;
mod payments;
mod people;
mod people_routes;
mod place;
mod places;
mod plan_letters;
mod plans;
mod rbac;
mod role_readers;
mod roles;
mod routes;
mod settings;
mod share;
mod signup;
#[cfg(test)]
mod tests;
mod tools;
mod waitlist;

use portal_engine::ai::PromptDef;
use portal_engine::boards::Board;
use portal_engine::error::ApiResult;
use portal_engine::extension::{BoxFuture, Draft, Extension, Via};
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use portal_engine::seal::Sealer;
use portal_engine::{presence, setup, tenancy};
use std::process::ExitCode;
use std::sync::Arc;

pub struct Admin {
    /// Answers for DNS and SMTP; tests swap in a fake.
    pub verifier: Arc<dyn email::Verifier>,
    /// Seals the numbers and files of identity documents; without a key none are taken.
    pub sealer: Option<Sealer>,
}

impl Extension for Admin {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            activity::ensure(records).await.map_err(|e| e.to_string())?;
            live::ensure(records).await.map_err(|e| e.to_string())?;
            chat::ensure(records).await.map_err(|e| e.to_string())?;
            contact::ensure(records).await.map_err(|e| e.message)?;
            signup::ensure(records).await.map_err(|e| e.message)?;
            calls::ensure(records).await.map_err(|e| e.to_string())?;
            call_records::ensure(records)
                .await
                .map_err(|e| e.to_string())?;
            health::ensure(records).await.map_err(|e| e.to_string())?;
            payments::ensure(records).await.map_err(|e| e.message)?;
            waitlist::ensure(records).await.map_err(|e| e.message)?;
            plan_letters::ensure(records).await.map_err(|e| e.message)?;
            identity::ensure(records).await.map_err(|e| e.message)?;
            onboarding::ensure(records).await.map_err(|e| e.message)
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::router(self)
            .merge(chat::router())
            .merge(code_channels::router())
            .merge(addresses::router())
            .merge(export::router())
            .merge(payments::router())
            .merge(places::router())
    }

    /// Photos, videos and documents of team chat, and recorded calls.
    fn uploads(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        chat_files::uploads().merge(call_records::uploads())
    }

    /// What anybody asks without signing in: the plans, the list to hear about them, whether a PIN code is served, the
    /// form to wait for a place, and what a new person does to start an account.
    fn public_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        plans::public_router()
            .merge(locations::public_router())
            .merge(waitlist::public_router())
            .merge(signup::public_router())
            .merge(share::public_router())
            .merge(call_records::public_router())
    }

    /// Plain members read what the generic API serves here; only owners and admins write it.
    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move {
            if matches!(draft.via, Via::Api | Via::Workflow) {
                let members = tenancy::members(&records.db, &draft.org).await?;
                let by = draft.actor.to_lowercase();
                if members.iter().any(|m| m.email == by && m.role == "member") {
                    return Err(routes::manager_only());
                }
            }
            if draft.module == locations::MODULE {
                locations::before_write(draft)?;
            }
            if draft.module == partners::MODULE {
                partners::before_write(draft);
            }
            Ok(())
        })
    }

    /// A portal that starts asks what it missed: Admin answers with the organizations' currencies. Other portals send
    /// what needs an owner's or admin's yes.
    fn bindings(&self) -> Vec<String> {
        let mut all = vec![setup::SNAPSHOT_REQUEST.to_owned()];
        all.extend(plans::bindings());
        all.extend(role_readers::bindings());
        all.extend(intake::bindings());
        all.extend(live::bindings());
        all.extend(health::bindings());
        all.extend(onboarding::bindings());
        all.push(waitlist::binding());
        all.push(payments::binding());
        all.push(contact::RESULTS.to_owned());
        all.push(portal_engine::asks::HEARD.to_owned());
        all
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a portal_engine::events::Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if contact::on_event(records, ev)
                .await
                .map_err(|e| e.message)?
                || signup::on_event(records, ev).await.map_err(|e| e.message)?
                || payments::on_event(records, ev)
                    .await
                    .map_err(|e| e.message)?
            {
                return Ok(());
            }
            if onboarding::on_event(records, ev)
                .await
                .map_err(|e| e.message)?
                || waitlist::on_event(records, ev)
                    .await
                    .map_err(|e| e.message)?
            {
                if ev.kind.starts_with("communications.messages.") {
                    plan_letters::on_event(records, ev)
                        .await
                        .map_err(|e| e.message)?;
                }
                return Ok(());
            }
            if ev.kind == setup::SNAPSHOT_REQUEST {
                setup::send_settings(records).await?;
                brand::tell_all(records).await.map_err(|e| e.message)?;
                role_readers::tell_all(records)
                    .await
                    .map_err(|e| e.message)?;
                if ev.source == plans::READER {
                    plans::tell_all(records).await.map_err(|e| e.message)?;
                }
            } else if ev.kind == activity::SEEN {
                return activity::seen(records, &ev.data)
                    .await
                    .map_err(|e| e.message);
            } else if ev.kind.ends_with(presence::SUFFIX) {
                return live::seen(records, ev).await.map_err(|e| e.message);
            } else if ev.kind.starts_with(health::APPEALS) {
                return health::on_appeal(records, ev).await.map_err(|e| e.message);
            } else if ev.kind.contains(".approval-requests.") {
                return intake::on_event(records, ev).await.map_err(|e| e.message);
            } else if ev.kind.starts_with("admin.membership-") {
                return plans::tell(records, &ev.org_id)
                    .await
                    .map_err(|e| e.message);
            } else if role_readers::heard(ev) {
                role_readers::tell(records, &ev.org_id)
                    .await
                    .map_err(|e| e.message)?;
            }
            people::on_event(records, ev).await
        })
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        let mut all = tools::tools(&self);
        all.extend(identity::tools());
        all.extend(chat_tools::tools());
        all.extend(code_channels::tools());
        all.extend(addresses::tools());
        all.extend(export::tools());
        all
    }

    fn boards(self: Arc<Self>) -> Vec<Board> {
        vec![live::board()]
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let mut all = awards::schedules();
        all.push(access_requests::schedule());
        all.push(chat_files::schedule());
        all.push(call_records::schedule());
        all
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        locations::prompts()
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    let sealer = match identity::sealer() {
        Ok(sealer) => sealer,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    portal_engine::run_with(
        DEFINITION,
        Some(Arc::new(Admin {
            verifier: Arc::new(email::Network),
            sealer,
        })),
    )
}
