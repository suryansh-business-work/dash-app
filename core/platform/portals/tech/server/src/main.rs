//! The Tech portal (tech.dashapp.cloud): engineering issues, releases and incidents, and the technical records an
//! organization runs on (feature flags, domains and DNS, certificates, rate limits, account deletions, environment
//! keys, backups, runtime errors, sign-in verifications, package updates). The definition (`../portal.json`) holds
//! the records; this crate adds the calculations and workflows on top: flag targeting and rollout, staging/production
//! DNS comparison, certificate and domain expiry, the rate-limit tester and simulator, deletion scheduling, the backup
//! schedule, runtime health, package grading, settings, the personal table API token, and the server's keys for
//! platform admins (Secrets), backups, containers and ready-made commands through the server tools, and the Razorpay account clients pay with (Payments).

mod accounts;
#[cfg(test)]
mod app_tests;
mod apps;
mod appstores;
mod builds;
mod changelog;
mod clock;
mod codes;
mod connect;
mod deletions;
mod desk;
mod dns;
mod dnsmanage;
mod domains;
mod envkeys;
mod errors;
mod flags;
mod holdings;
mod incidents;
mod installs;
mod it;
mod it_desk;
#[cfg(test)]
mod it_tests;
#[cfg(test)]
mod job_tests;
mod jobs;
mod keys;
mod leaving;
#[cfg(test)]
mod leaving_tests;
#[cfg(test)]
mod limit_tests;
mod limits;
mod lookups;
mod mails;
mod manifest;
mod mcp;
mod meetings;
mod meetings_api;
#[cfg(test)]
mod meetings_tests;
mod modes;
mod monitors;
mod notetaker;
#[cfg(test)]
mod ops_tests;
mod own_errors;
mod pace;
mod packages;
#[cfg(test)]
mod page_tests;
mod pages;
mod payments;
#[cfg(test)]
mod people_tests;
mod portals;
mod preflight;
mod probe;
mod ratelimit;
mod readings;
mod registry;
#[cfg(test)]
mod report_tests;
mod reports;
mod routes;
mod runtime;
mod schedule;
mod secrets;
mod selfservice;
mod server;
mod servertools;
#[cfg(test)]
mod servertools_tests;
mod settings;
mod signinlength;
mod signins;
mod speech;
mod speech_review;
#[cfg(test)]
mod speech_tests;
mod status;
#[cfg(test)]
mod status_tests;
mod store;
mod store_mcp;
#[cfg(test)]
mod store_tests;
mod storework;
mod subscribers;
#[cfg(test)]
mod tests;
mod traces;
mod trail;
mod unlock;
mod upkeep;
mod usage;

use portal_engine::ai::PromptDef;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::links::PublicPage;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// `secrets`: the server's keys file (`TECH_SECRETS_FILE`), when the deployment mounts one.
#[derive(Default)]
pub struct Tech {
    pub secrets: secrets::SecretsFile,
    /// `PAYMENTS_KEY`: seals the Razorpay secrets for the Client portal.
    pub payments: payments::Payments,
    /// How monitors and domain checks reach the internet.
    pub net: probe::Net,
    /// The rate limiter of this process.
    pub limits: limits::Live,
    /// The machine this runs on.
    pub machine: server::Machine,
    /// The program that makes backups and handles the containers (`SERVER_TOOLS_URL`), when this server has one.
    pub tools: servertools::ServerTools,
}

impl Extension for Tech {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async {
            let db = &records.db;
            store::ensure_indexes(db).await?;
            let said = |e: mongodb::error::Error| e.to_string();
            monitors::ensure_indexes(db).await.map_err(said)?;
            incidents::ensure_indexes(db).await.map_err(said)?;
            meetings::ensure_indexes(db).await.map_err(said)?;
            errors::ensure_indexes(db).await.map_err(said)?;
            keys::ensure_indexes(db).await.map_err(said)?;
            limits::ensure_indexes(db).await.map_err(said)?;
            server::ensure_indexes(db).await.map_err(said)?;
            trail::ensure_indexes(db).await.map_err(said)?;
            mails::ensure_indexes(db).await.map_err(said)?;
            codes::ensure_indexes(db).await.map_err(said)?;
            holdings::ensure_indexes(db).await.map_err(said)?;
            subscribers::ensure_indexes(db).await.map_err(said)?;
            apps::ensure_indexes(db).await.map_err(said)?;
            appstores::ensure_indexes(db).await.map_err(said)?;
            installs::ensure_indexes(db).await.map_err(said)?;
            own_errors::ensure_indexes(db).await.map_err(said)?;
            builds::ensure_indexes(db).await.map_err(said)?;
            dnsmanage::ensure_indexes(db).await.map_err(said)?;
            connect::LINE.ensure_indexes(db).await.map_err(said)?;
            it_desk::ensure_indexes(db).await.map_err(said)?;
            pace::ensure_indexes(db).await.map_err(said)?;
            usage::ensure_indexes(db).await.map_err(said)?;
            speech::ensure_indexes(db).await.map_err(said)?;
            signins::ensure_indexes(db).await.map_err(said)
        })
    }

    fn bindings(&self) -> Vec<String> {
        let any = |what: &str| format!("*.{what}");
        let mut all: Vec<String> = holdings::bindings().collect();
        all.extend([
            errors::HEARD.to_owned(),
            portal_engine::setup::SNAPSHOT_REQUEST.to_owned(),
            any(&format!("{}.created", portal_engine::limits::BLOCKED)),
            any(portal_engine::limits::COUNTS),
            any(portal_engine::pace::TOLD),
        ]);
        all.extend(leaving::HEARD.map(str::to_owned));
        all.extend(mails::HEARD.map(str::to_owned));
        all.extend(builds::HEARD.map(str::to_owned));
        all.extend(builds::RELEASES.map(str::to_owned));
        all.extend(meetings::HEARD.map(str::to_owned));
        all.push(portal_engine::asks::HEARD.to_owned());
        all.extend(own_errors::BINDINGS.map(str::to_owned));
        all.push(notetaker::HEARD.to_owned());
        all.push(reports::HEARD.to_owned());
        all
    }

    fn definitions(&self) -> bool {
        true
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        let mut all = changelog::prompts();
        all.extend(speech_review::prompts());
        all
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if ev.kind == errors::HEARD {
                errors::heard(records, ev).await.map_err(|e| e.message)?;
            }
            if mails::HEARD.contains(&ev.kind.as_str()) {
                mails::heard(records, ev).await.map_err(|e| e.message)?;
            }
            if builds::HEARD.contains(&ev.kind.as_str()) {
                builds::heard(records, ev).await.map_err(|e| e.message)?;
            }
            if meetings::HEARD.contains(&ev.kind.as_str()) {
                meetings::heard(records, ev).await.map_err(|e| e.message)?;
            }
            if builds::RELEASES.contains(&ev.kind.as_str()) && ev.source == "tech" {
                builds::about_release(records, ev).await;
            }
            reports::heard(records, ev).await.map_err(|e| e.message)?;
            connect::LINE.heard(records, ev).await?;
            it_desk::heard(records, ev).await.map_err(|e| e.message)?;
            holdings::heard(records, ev).await.map_err(|e| e.message)?;
            leaving::heard(records, ev).await.map_err(|e| e.message)?;
            own_errors::heard(records, ev)
                .await
                .map_err(|e| e.message)?;
            if ev.kind == portal_engine::setup::SNAPSHOT_REQUEST {
                modes::tell(records, true).await.map_err(|e| e.message)?;
                notetaker::tell(records, true)
                    .await
                    .map_err(|e| e.message)?;
                signinlength::tell(records).await.map_err(|e| e.message)?;
            }
            notetaker::on_event(records, ev)
                .await
                .map_err(|e| e.message)?;
            server::stress_reported(records, &self.machine, ev).await?;
            pace::heard(records, ev).await.map_err(|e| e.message)?;
            readings::on_event(records, ev).await?;
            limits::on_event(records, ev).await.map_err(|e| e.message)?;
            Ok(())
        })
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async move {
            match draft.module.as_str() {
                monitors::MONITORS => monitors::before_write(records, draft).await,
                incidents::INCIDENTS | incidents::MAINTENANCE => {
                    incidents::before_write(records, draft).await
                }
                reports::REPORTS => reports::before_write(draft),
                envkeys::MODULE => envkeys::before_write(draft),
                name if name.starts_with("it-") => it::before_write(records, draft).await,
                _ => Ok(()),
            }
        })
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        let (checks, domains) = (self.net.clone(), self.net.clone());
        let day = Duration::from_secs(86_400);
        let limits = self.limits.clone();
        let (lists, machine) = (self.net.clone(), self.machine.clone());
        let (tools, notes) = (self.tools.clone(), self.machine.clone());
        let used = self.tools.clone();
        vec![
            Schedule::every("tech.note-taker", notetaker::EVERY, move |records| {
                let machine = notes.clone();
                async move { notetaker::sweep(&records, &machine).await }
            }),
            Schedule::every("tech.monitors", Duration::from_secs(60), move |records| {
                let net = checks.clone();
                async move {
                    incidents::keep_time(&records).await?;
                    monitors::sweep(&records, &net).await
                }
            }),
            Schedule::every(
                "tech.status-emails",
                Duration::from_secs(60),
                |records| async move { subscribers::sweep(&records).await },
            ),
            Schedule::every(
                "tech.portal-modes",
                Duration::from_secs(60),
                |records| async move { modes::tell(&records, false).await.map_err(|e| e.message) },
            ),
            Schedule::every("tech.it", day, |records| async move {
                it_desk::sweep(&records).await
            }),
            Schedule::every("tech.limits", Duration::from_secs(60), move |records| {
                let live = limits.clone();
                async move { limits::sweep(&records, &live).await }
            }),
            Schedule::every("tech.server-tools", servertools::EVERY, move |records| {
                let tools = tools.clone();
                async move { servertools::sweep(&records, &tools).await }
            }),
            Schedule::every("tech.container-usage", servertools::EVERY, move |records| {
                let tools = used.clone();
                async move { usage::keep(&records, &tools).await }
            }),
            Schedule::every("tech.server", server::EVERY, move |records| {
                let machine = machine.clone();
                async move { readings::keep(&records, &machine).await }
            }),
            Schedule::every(
                "tech.portal-answers",
                readings::PORTALS_EVERY,
                |records| async move { readings::ask_portals(&records).await },
            ),
            Schedule::every("tech.readings", readings::EVERY, |records| async move {
                readings::look(&records).await
            }),
            Schedule::every("tech.upkeep", day, move |records| {
                let net = lists.clone();
                async move { upkeep::sweep(&records, &net).await }
            })
            .lease(Duration::from_secs(3600)),
            Schedule::every("tech.domains", day, move |records| {
                let net = domains.clone();
                async move {
                    domains::sweep(&records, &net).await?;
                    lookups::sweep(&records, &net).await
                }
            })
            .lease(Duration::from_secs(3600)),
            Schedule::every(
                "tech.deletions",
                Duration::from_secs(3600),
                |records| async move { accounts::sweep(&records).await },
            ),
            Schedule::every(
                "tech.job-health",
                Duration::from_secs(60),
                |records| async move { jobs::snapshot(&records).await },
            ),
            Schedule::every("tech.sign-ins", day, |records| async move {
                signins::sweep(&records).await
            })
            .lease(Duration::from_secs(3600)),
        ]
    }

    fn public_pages(self: Arc<Self>) -> Vec<PublicPage> {
        vec![status::page(), subscribers::page(), selfservice::page()]
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        let mut all = mcp::tools(&self.net);
        all.extend(speech::tools());
        all.extend(speech_review::tools());
        all.extend(meetings_api::tools());
        all.push(servertools::tool(&self.tools));
        all
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        keys::public_router()
            .merge(limits::public_router(self.limits.clone()))
            .merge(signins::public_router())
            .merge(reports::public_router())
            .merge(apps::public_router())
            .merge(installs::public_router())
            .merge(speech::public_router())
    }

    fn uploads(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        servertools::uploads(self.tools.clone())
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        let secrets = self.secrets.clone();
        let payments = self.payments.clone();
        let net = self.net.clone();
        routes::router(self.limits.clone())
            .merge(limits::router(self.limits.clone()))
            .merge(upkeep::router(net.clone(), secrets.clone()))
            .merge(server::router(self.machine.clone()))
            .merge(servertools::router(self.tools.clone()))
            .merge(usage::router())
            .merge(notetaker::router(self.machine.clone()))
            .merge(secrets::router(secrets))
            .merge(payments::router(payments))
            .merge(lookups::router(net.clone()))
            .merge(desk::router(net))
            .merge(accounts::router())
            .merge(subscribers::router())
            .merge(builds::router())
            .merge(dnsmanage::router())
            .merge(apps::router())
            .merge(appstores::router())
            .merge(storework::router())
            .merge(changelog::router())
            .merge(modes::router())
            .merge(unlock::router())
            .merge(signins::router())
            .merge(reports::router())
            .merge(meetings_api::router())
            .merge(speech::router())
            .merge(speech_review::router())
            .merge(it::router())
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    let tech = Tech {
        secrets: secrets::SecretsFile(std::env::var_os("TECH_SECRETS_FILE").map(Into::into)),
        payments: payments::Payments::from_env(),
        net: probe::Net::default(),
        limits: limits::Live::default(),
        machine: server::Machine::default(),
        tools: servertools::ServerTools::from_env(),
    };
    portal_engine::run_with(DEFINITION, Some(Arc::new(tech)))
}
