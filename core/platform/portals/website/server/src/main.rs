//! The Website portal (website.dashapp.cloud). The definition (`../portal.json`) holds the records: sites, pages,
//! components, collection entries, the blog, newsroom and solutions, job posts and applications, navigation,
//! subscribers and form submissions. This crate adds what records cannot do: the designer's drafts, publishing and
//! versions, live blocks and collection pages, preview links, each site's design system and code, what search engines get, scheduled posts going live,
//! gigs and the freelancers who take them, careers rules (a job's standing, applying, counts), the website's pictures, and the public API the organization's
//! live site reads and posts to.

mod audience;
mod banners;
mod captions;
mod careers;
mod consent;
mod content;
mod domains;
mod films;
mod fonts;
mod forms;
mod gigs;
mod guards;
mod images;
mod items;
mod languages;
mod links;
mod live;
mod mail;
mod partner_pages;
mod preview;
mod pricing;
mod profiles;
mod public;
mod replies;
mod routes;
mod rules;
mod seo;
mod serve;
mod settings;
mod setups;
mod store;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_banners;
#[cfg(test)]
mod tests_captions;
#[cfg(test)]
mod tests_forms;
#[cfg(test)]
mod tests_gigs;
#[cfg(test)]
mod tests_languages;
#[cfg(test)]
mod tests_live;
#[cfg(test)]
mod tests_partner_pages;
#[cfg(test)]
mod tests_roles;
#[cfg(test)]
mod tests_sites;
mod tools;
mod uploads;
mod usage;

use axum::Router;
use axum::routing::get;
use portal_engine::ai::PromptDef;
use portal_engine::error::ApiResult;
use portal_engine::events::Envelope;
use portal_engine::extension::{BoxFuture, Draft, Extension};
use portal_engine::http::AppState;
use portal_engine::jobs::JobKind;
use portal_engine::mail::MailOutbox;
use portal_engine::mcp::McpTool;
use portal_engine::records::Records;
use portal_engine::schedule::Schedule;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// A portal started and asks for what it missed.
const STARTED: &str = "platform.snapshot.requested";

/// What the Client portal needs again when it starts: what partners may do here.
async fn tell_client(records: &Records) -> ApiResult<()> {
    gigs::setup::tell_all(records).await?;
    partner_pages::setup::tell_all(records).await
}

pub struct Website;

impl Extension for Website {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let made = async {
                store::ensure_indexes(&records.db).await?;
                uploads::ensure_indexes(&records.db).await?;
                careers::ensure_indexes(&records.db).await?;
                domains::ensure_indexes(&records.db).await?;
                links::ensure_indexes(&records.db).await?;
                gigs::ensure_indexes(&records.db).await?;
                partner_pages::ensure_indexes(&records.db).await?;
                captions::ensure_indexes(&records.db).await?;
                languages::kept::ensure_indexes(&records.db).await?;
                banners::ensure_indexes(&records.db).await?;
                consent::ensure_indexes(&records.db).await?;
                forms::ensure_indexes(&records.db).await
            };
            made.await.map_err(|e| e.to_string())
        })
    }

    fn bindings(&self) -> Vec<String> {
        links::bindings()
            .chain(
                [
                    pricing::EVENT,
                    profiles::EVENTS,
                    forms::SHOP_SIGNUP,
                    gigs::partner::REQUEST,
                    partner_pages::ask::PAGE_EVENTS,
                    partner_pages::EVENTS,
                    STARTED,
                    portal_engine::asks::HEARD,
                ]
                .map(str::to_owned),
            )
            .collect()
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if ev.kind == pricing::EVENT {
                pricing::keep(records, ev).await?;
            }
            // Integrations' answer to what this portal asked of it: the captions written down.
            if ev.kind == portal_engine::asks::HEARD {
                return captions::LINE.heard(records, ev).await;
            }
            let heard = match ev.kind.as_str() {
                gigs::partner::REQUEST => gigs::partner::hear(records, ev).await,
                forms::SHOP_SIGNUP => forms::shop_signup(records, ev).await,
                partner_pages::ask::REQUEST => partner_pages::ask::hear(records, ev).await,
                STARTED if ev.source == "client" => tell_client(records).await,
                _ => partner_pages::ask::changed(records, ev).await,
            };
            heard.map_err(|e| e.message)?;
            profiles::keep(records, ev).await?;
            partner_pages::keep(records, ev).await?;
            links::keep(records, ev).await
        })
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(guards::check(records, draft))
    }

    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        vec![
            Schedule::every(
                "website.publish-due",
                Duration::from_secs(60),
                |records| async move { content::publish_due(&records).await },
            ),
            Schedule::every(
                "website.held-files",
                Duration::from_secs(24 * 3600),
                |records| async move { uploads::sweep(&records).await },
            ),
            Schedule::every(
                "website.domains",
                Duration::from_secs(6 * 3600),
                |records| async move { domains::check_all(&records).await },
            ),
            Schedule::every(
                "website.translate-new",
                Duration::from_secs(3600),
                |records| async move { languages::kept::due(&records).await },
            ),
        ]
    }

    fn jobs(self: Arc<Self>) -> Vec<JobKind> {
        vec![JobKind::new(languages::kept::JOB, languages::kept::step).shared()]
    }

    fn ai_prompts(&self) -> Vec<PromptDef> {
        languages::kept::prompts()
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        tools::all()
            .into_iter()
            .chain(gigs::tools())
            .chain(partner_pages::tools())
            .chain(captions::tools())
            .chain(languages::tools())
            .chain(replies::tools())
            .chain(banners::tools())
            .chain(consent::tools())
            .collect()
    }

    /// Emails to applicants, HR, visitors and subscribers are `notices`; Communications sends them.
    fn mail_outbox(&self) -> Option<MailOutbox> {
        Some(mail::outbox())
    }

    /// Designs and previews show images and videos from anywhere on https (a page's pictures live on the site's own CDN)
    /// and the Google fonts a site uses.
    fn csp(&self) -> Option<&'static str> {
        Some(CSP)
    }

    fn routes(self: Arc<Self>) -> Router<AppState> {
        routes::router(self)
    }

    /// The live site's API: visitors' browsers call it from the organization's own domain (CORS, no write guard).
    fn public_routes(self: Arc<Self>) -> Router<AppState> {
        public::router(self)
    }

    /// The pictures and fonts of the organization's websites, for its live sites to show, and the sites themselves on
    /// the organization's own domains.
    fn root_routes(self: Arc<Self>) -> Router<AppState> {
        Router::new()
            .route("/media/{org}/{id}", get(images::show))
            .route("/media/{org}/fonts/{file}", get(fonts::show))
            .route("/media/{org}/video/{file}", get(films::show))
            .route("/site", get(domains::serve_page))
            .route("/site/{*path}", get(domains::serve_page))
    }
}

const CSP: &str = "default-src 'self'; img-src 'self' data: https:; media-src 'self' https:; \
style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' data: https://fonts.gstatic.com; connect-src 'self'; frame-src 'self'; frame-ancestors 'self'; base-uri 'self'; form-action 'self'; object-src 'none'";

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    portal_engine::run_with(DEFINITION, Some(Arc::new(Website)))
}
