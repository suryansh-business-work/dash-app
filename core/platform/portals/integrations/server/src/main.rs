//! The Integrations portal (integrations.dashapp.cloud): each organization's WhatsApp, SMS, calling, email, social
//! and maps providers. The engine runs records, sign-in and events; this crate adds connections and sending.

mod access;
#[cfg(test)]
mod access_tests;
mod adapters;
mod ai;
mod ai_catalogue;
#[cfg(test)]
mod ai_catalogue_tests;
mod ai_defaults;
mod ai_limits;
#[cfg(test)]
mod ai_limits_tests;
#[cfg(test)]
mod ai_tests;
mod ai_tools;
mod aisensy;
mod analytics;
mod app_stores;
mod asks;
#[cfg(test)]
mod asks_tests;
mod attachments;
mod calendar;
#[cfg(test)]
mod calendar_tests;
mod call_costs;
mod calls;
mod carrier;
#[cfg(test)]
mod carrier_tests;
mod chat;
mod code;
mod codes;
#[cfg(test)]
mod codes_tests;
mod data;
#[cfg(test)]
mod data_tests;
mod dispatch;
mod dns;
mod domains;
mod drive;
#[cfg(test)]
mod drive_tests;
mod email;
#[cfg(test)]
mod email_tests;
mod gateway;
mod google_business;
#[cfg(test)]
mod google_business_tests;
mod health;
#[cfg(test)]
mod health_tests;
mod http;
mod imap;
#[cfg(test)]
mod imap_tests;
mod inbound;
#[cfg(test)]
mod inbound_tests;
mod kyc;
mod live_calls;
#[cfg(test)]
mod live_calls_tests;
mod lookups;
#[cfg(test)]
mod lookups_tests;
mod mailbox;
mod mailbox_own;
#[cfg(test)]
mod mailbox_own_tests;
#[cfg(test)]
mod mailbox_tests;
mod mailbox_work;
#[cfg(test)]
mod mailbox_work_tests;
mod maps;
mod media;
#[cfg(test)]
mod media_tests;
mod messaging;
#[cfg(test)]
mod messaging_tests;
#[cfg(test)]
mod mock_tests;
mod models;
mod oauth;
#[cfg(test)]
mod oauth_tests;
mod ops;
#[cfg(test)]
mod ops_tests;
mod ops_tools;
mod pages;
#[cfg(test)]
mod pages_tests;
mod payments;
#[cfg(test)]
mod payments_tests;
mod payments_tools;
mod paypal;
mod pickup;
#[cfg(test)]
mod pickup_tests;
mod play_store;
mod portals_map;
#[cfg(test)]
mod probe_tests;
mod providers;
mod push;
#[cfg(test)]
mod push_tests;
mod razorpay;
mod reads;
mod receipts;
#[cfg(test)]
mod receipts_tests;
mod reconcile;
mod recordings;
mod requests;
mod requests_in;
mod rings;
#[cfg(test)]
mod rings_tests;
mod routes;
#[cfg(test)]
mod routes_tests;
mod sends;
#[cfg(test)]
mod sends_tests;
mod services;
#[cfg(test)]
mod services_tests;
mod services_tools;
mod shipping;
#[cfg(test)]
mod shipping_tests;
mod shipping_tools;
mod shiprocket;
mod signatures;
mod slack;
mod slack_work;
mod slot_status;
#[cfg(test)]
mod slot_tests;
mod social;
mod social_insights;
mod social_read;
mod social_sync;
#[cfg(test)]
mod social_sync_tests;
#[cfg(test)]
mod social_tests;
mod social_work;
mod sources;
mod storage;
mod store;
#[cfg(test)]
mod store_work_tests;
mod stores;
mod stripe;
mod template_new;
mod template_shape;
mod templates;
#[cfg(test)]
mod templates_tests;
mod tools;
mod transfer;
#[cfg(test)]
mod transfer_tests;
mod truecaller;
mod vault;
mod vobiz;
#[cfg(test)]
mod vobiz_tests;
mod voice;
mod voice_agent;
#[cfg(test)]
mod voice_agent_tests;
mod warmup;
#[cfg(test)]
mod warmup_tests;
mod webhooks;
mod webmail;
#[cfg(test)]
mod webmail_tests;
mod whatsapp;
mod whatsapp_work;
#[cfg(test)]
mod whatsapp_work_tests;
#[cfg(test)]
mod workflow_tests;
#[cfg(test)]
mod workspace_tests;

use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Extension};
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use portal_engine::seal::Sealer;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
pub struct Integrations {
    pub vault: vault::Vault,
    pub ctx: http::Ctx,
    /// How many questions to models and lookups run at once; the rest wait their turn.
    pub asking: Arc<tokio::sync::Semaphore>,
    /// How many customers' notifications go to their devices at once.
    pub pushing: Arc<tokio::sync::Semaphore>,
    /// Opens the bank accounts Finance sends along with a payout; without it none can be paid or checked.
    pub transit: Option<Sealer>,
    /// This portal's public address: where providers report what becomes of a message.
    pub origin: String,
}

/// Questions to models answered at the same time.
pub const ASKING: usize = 32;
/// Customers notified at the same time.
const PUSHING: usize = 8;

impl Extension for Integrations {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let db = &records.db;
            store::init(db).await.map_err(|e| e.to_string())?;
            receipts::init(db).await.map_err(|e| e.to_string())?;
            webhooks::init(db).await.map_err(|e| e.to_string())?;
            calls::init(db).await.map_err(|e| e.to_string())?;
            push::init(db).await.map_err(|e| e.to_string())?;
            ai_limits::init(db).await.map_err(|e| e.to_string())?;
            reconcile::init(db).await.map_err(|e| e.to_string())?;
            call_costs::init(db).await.map_err(|e| e.to_string())?;
            pickup::init(db).await.map_err(|e| e.to_string())?;
            truecaller::init(db).await.map_err(|e| e.to_string())?;
            shipping::init(db).await.map_err(|e| e.to_string())?;
            payments::init(db).await.map_err(|e| e.to_string())?;
            mailbox::init(db).await.map_err(|e| e.to_string())?;
            social_sync::init(db).await.map_err(|e| e.to_string())?;
            asks::init(db).await.map_err(|e| e.to_string())?;
            codes::init(db).await.map_err(|e| e.to_string())?;
            access::init(db).await.map_err(|e| e.to_string())?;
            requests_in::init(db).await.map_err(|e| e.to_string())?;
            sends::init(db).await.map_err(|e| e.to_string())
        })
    }

    /// Send requests from other portals. The super admin's answers to integration requests (`superadmin.#`) come
    /// to every portal already.
    fn bindings(&self) -> Vec<String> {
        let mut all = dispatch::bindings();
        all.extend(push::bindings());
        all.extend(ai_limits::bindings());
        all
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if ev.kind == inbound::SNAPSHOT {
                return inbound::on_snapshot(self, records, ev).await;
            }
            if mailbox_own::is_about_people(ev) {
                return mailbox_own::heard(self, records, ev).await;
            }
            if ev.kind == requests::ANSWER {
                return requests::answer(records, ev).await;
            }
            if ev.kind.starts_with("marketing.push-devices.") {
                return push::on_device(self, records, ev).await;
            }
            if ai_limits::is_one(ev) {
                return ai_limits::hear(&records.db, ev).await;
            }
            if dispatch::is_ai_request(ev) {
                // A model takes up to two minutes: answer on the side, so codes and messages are not held up.
                let (ext, records, ev) = (self.clone(), records.clone(), ev.clone());
                tokio::spawn(async move {
                    let _turn = ext.asking.clone().acquire_owned().await;
                    if let Err(e) = dispatch::answer(&ext, &records, &ev).await {
                        tracing::error!(org = %ev.org_id, request = %ev.id, error = %e, "answering an AI request failed");
                    }
                });
                return Ok(());
            }
            if dispatch::is_lookup(ev) {
                // On the side too: a mailbox's own server may keep an email check waiting for a minute.
                let (ext, records, ev) = (self.clone(), records.clone(), ev.clone());
                tokio::spawn(async move {
                    if let Err(e) = dispatch::look_up(&ext, &records, &ev).await {
                        tracing::error!(org = %ev.org_id, request = %ev.id, error = %e, "answering a lookup failed");
                    }
                });
                return Ok(());
            }
            if ev.kind == social::REMOVALS {
                return social::on_removal(self, records, ev).await;
            }
            if ev.kind == social_work::REQUESTS {
                // Threads takes a moment to read a reply.
                let (ext, records, ev) = (self.clone(), records.clone(), ev.clone());
                tokio::spawn(async move {
                    if let Err(e) = social_work::on_request(&ext, &records, &ev).await {
                        tracing::error!(org = %ev.org_id, request = %ev.id, error = %e, "work on a social account failed");
                    }
                });
                return Ok(());
            }
            if requests_in::is_request(ev) {
                // A provider may take a few calls to answer.
                let (ext, records, ev) = (self.clone(), records.clone(), ev.clone());
                tokio::spawn(async move {
                    if let Err(e) = requests_in::on_request(&ext, &records, &ev).await {
                        tracing::error!(org = %ev.org_id, request = %ev.id, error = %e, "answering a connection request failed");
                    }
                });
                return Ok(());
            }
            if ev.kind == asks::REQUESTS {
                // A person waits for it, and Slack may take a few calls.
                let (ext, records, ev) = (self.clone(), records.clone(), ev.clone());
                tokio::spawn(async move {
                    if let Err(e) = asks::on_request(&ext, &records, &ev).await {
                        tracing::error!(org = %ev.org_id, request = %ev.id, error = %e, "answering a provider request failed");
                    }
                });
                return Ok(());
            }
            if payments::is_request(ev) {
                // A gateway may take a minute. What breaks off here is taken up again by the schedule.
                let (ext, records, ev) = (self.clone(), records.clone(), ev.clone());
                tokio::spawn(async move {
                    if let Err(e) = payments::on_request(&ext, &records, &ev).await {
                        tracing::error!(org = %ev.org_id, request = %ev.id, error = %e, "handling a payment request failed");
                    }
                });
                return Ok(());
            }
            if shipping::is_request(ev) {
                // Booking takes the courier several calls.
                let (ext, records, ev) = (self.clone(), records.clone(), ev.clone());
                tokio::spawn(async move {
                    if let Err(e) = shipping::on_request(&ext, &records, &ev).await {
                        tracing::error!(org = %ev.org_id, request = %ev.id, error = %e, "answering a courier request failed");
                    }
                });
                return Ok(());
            }
            dispatch::handle(self, records, ev).await
        })
    }

    /// Map previews: OpenStreetMap-style tiles and Google or Mapbox static images come from the provider.
    fn csp(&self) -> Option<&'static str> {
        Some(CSP)
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::router(self.clone())
            .merge(inbound::routes(self.clone()))
            .merge(webhooks::routes(self.clone()))
            .merge(templates::routes(self.clone()))
            .merge(calls::routes(self.clone()))
            .merge(carrier::routes(self.clone()))
            .merge(slack::routes(self.clone()))
            .merge(models::routes(self.clone()))
            .merge(ai_catalogue::routes(self.clone()))
            .merge(ai_defaults::routes(self.clone()))
            .merge(whatsapp::routes(self.clone()))
            .merge(reconcile::routes(self.clone()))
            .merge(shipping::routes(self.clone()))
            .merge(mailbox::routes(self.clone()))
            .merge(warmup::routes(self.clone()))
            .merge(social_sync::routes(self.clone()))
            .merge(portals_map::routes())
            .merge(access::routes(self.clone()))
            .merge(slot_status::routes())
            .merge(ops_tools::routes(self.clone()))
            .merge(vobiz::routes())
            .merge(health::routes(self))
    }

    /// Where providers post the messages people send and what became of ours, and where carriers ask about a call.
    fn public_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        webhooks::public_routes(self.clone())
            .merge(recordings::routes(self.clone()))
            .merge(truecaller::routes(self.clone()))
            .merge(pickup::routes(self.clone()))
            .merge(live_calls::routes(self))
    }

    /// Where a person types the code that was sent to them.
    fn public_pages(self: Arc<Self>) -> Vec<portal_engine::links::PublicPage> {
        vec![codes::page(self)]
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::tools(&self)
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let social = self.clone();
        let (
            sending,
            reading,
            asking,
            listing,
            following,
            opening,
            paying,
            settling,
            pricing,
            testing,
        ) = (
            self.clone(),
            self.clone(),
            self.clone(),
            self.clone(),
            self.clone(),
            self.clone(),
            self.clone(),
            self.clone(),
            self.clone(),
            self,
        );
        vec![
            Schedule::every("sends.retry", Duration::from_secs(20), move |records| {
                let ext = sending.clone();
                async move { sends::sweep(&ext, &records).await }
            }),
            Schedule::every(
                "slots.sync",
                Duration::from_secs(60),
                |records| async move { slot_status::sweep(&records).await },
            )
            .lease(Duration::from_secs(300)),
            Schedule::every(
                "codes.expire",
                Duration::from_secs(60),
                |records| async move { codes::sweep(&records).await },
            ),
            Schedule::every("templates.sync", Duration::from_secs(300), move |records| {
                let ext = reading.clone();
                async move { templates::sweep(&ext, &records).await }
            }),
            Schedule::every(
                "deliveries.reconcile",
                Duration::from_secs(1800),
                move |records| {
                    let ext = asking.clone();
                    async move { reconcile::sweep(&ext, &records).await }
                },
            ),
            Schedule::every("calls.costs", Duration::from_secs(60), move |records| {
                let ext = pricing.clone();
                async move { call_costs::sweep(&ext, &records).await }
            })
            .lease(Duration::from_secs(900)),
            Schedule::every("models.sync", Duration::from_secs(900), move |records| {
                let ext = listing.clone();
                async move { ai_catalogue::sweep(&ext, &records).await }
            })
            .lease(Duration::from_secs(1800)),
            Schedule::every("mailboxes.read", Duration::from_secs(60), move |records| {
                let ext = opening.clone();
                async move { mailbox::sweep(&ext, &records).await }
            })
            .lease(Duration::from_secs(900)),
            Schedule::every("social.read", Duration::from_secs(60), move |records| {
                let ext = social.clone();
                async move { social_sync::sweep(&ext, &records).await }
            })
            .lease(Duration::from_secs(900)),
            Schedule::every(
                "shipments.track",
                Duration::from_secs(900),
                move |records| {
                    let ext = following.clone();
                    async move { shipping::sweep(&ext, &records).await }
                },
            )
            .lease(Duration::from_secs(1800)),
            Schedule::every("payments.follow", Duration::from_secs(60), move |records| {
                let ext = paying.clone();
                async move { payments::sweep(&ext, &records).await }
            })
            .lease(Duration::from_secs(1800)),
            Schedule::every(
                "settlements.read",
                Duration::from_secs(900),
                move |records| {
                    let ext = settling.clone();
                    async move { payments::sweep_settlements(&ext, &records).await }
                },
            )
            .lease(Duration::from_secs(1800)),
            Schedule::every(
                "connections.retest",
                Duration::from_secs(600),
                move |records| {
                    let ext = testing.clone();
                    async move { health::sweep(&ext, &records).await }
                },
            )
            .lease(Duration::from_secs(1800)),
        ]
    }
}

const CSP: &str = "default-src 'self'; img-src 'self' data: https:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; \
connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'";

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return portal_engine::run_with(DEFINITION, None);
    }
    let dev = std::env::var("PORTAL_DEV").is_ok_and(|v| v == "1" || v == "true");
    let key = match std::env::var("INTEGRATIONS_KEY") {
        Ok(k) => k,
        // Development only: a fixed key, so local data survives restarts. Refused with an https origin by the engine.
        Err(_) if dev => portal_engine::seal::DEV_KEY.to_owned(),
        Err(_) => {
            eprintln!("INTEGRATIONS_KEY is required (openssl rand -base64 32)");
            return ExitCode::FAILURE;
        }
    };
    let vault = match vault::Vault::from_base64(&key) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let origin = std::env::var("PUBLIC_ORIGIN").unwrap_or_else(|_| {
        format!(
            "http://localhost:{}",
            std::env::var("PORT").unwrap_or_else(|_| "9116".into())
        )
    });
    // A key that is there must be a right one; without it Finance pays by hand.
    let transit = match Sealer::from_env(payments::TRANSIT) {
        Ok(s) => Some(s),
        Err(e) if std::env::var(payments::TRANSIT).is_ok_and(|v| !v.is_empty()) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
        Err(_) => None,
    };
    voice::init(&origin, key.as_bytes());
    portal_engine::run_with(
        DEFINITION,
        Some(Arc::new(Integrations {
            vault,
            ctx: if dev {
                http::Ctx::local()
            } else {
                http::Ctx::new()
            },
            asking: Arc::new(tokio::sync::Semaphore::new(ASKING)),
            pushing: Arc::new(tokio::sync::Semaphore::new(PUSHING)),
            transit,
            origin,
        })),
    )
}
