//! The CRM portal (crm.dashapp.cloud). The definition (`../portal.json`) holds the records; this crate adds what
//! the generic pages cannot do: the lead pipeline with its configurable stages and stage history, custom lead
//! fields, the lead quality score (models with drafts and versions, evidence, automatic checks), the leads dashboard,
//! funnel and quality analytics, lead research, moving and importing leads, the email verifier, email-template
//! rendering and broadcasts.

mod checks;
mod data;
mod leads;
mod quality;
mod research;
mod routes;
mod rules;
mod sales;
mod stages;
mod store;
mod templates;
#[cfg(test)]
mod tests;
mod tools;
mod who;

use portal_engine::extension::{BoxFuture, Extension};
use portal_engine::records::Records;
use std::process::ExitCode;
use std::sync::Arc;

/// Where the email verifier asks whether a domain takes mail (DNS over HTTPS, JSON answers).
const DNS_URL: &str = "https://cloudflare-dns.com/dns-query";

pub struct Crm {
    pub http: reqwest::Client,
    /// DNS-over-HTTPS endpoint (`CRM_DNS_URL`); tests point it at a local mock.
    pub dns: String,
    /// The outside providers (search, social, SMTP verifier); None reads them from the environment.
    pub providers: Option<quality::providers::Providers>,
}

impl Crm {
    pub fn new(dns: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(8))
                .redirect(reqwest::redirect::Policy::limited(5))
                .user_agent("dashapp-crm/1.0 (+https://dashapp.cloud)")
                .build()
                .unwrap_or_default(),
            dns: dns.into(),
            providers: None,
        }
    }

    /// The same client with these providers (tests point them at local mocks).
    #[must_use]
    pub fn with_providers(mut self, providers: quality::providers::Providers) -> Self {
        self.providers = Some(providers);
        self
    }

    /// The providers in use: the ones set, else the environment's.
    pub fn providers(&self) -> quality::providers::Providers {
        self.providers
            .clone()
            .unwrap_or_else(quality::providers::Providers::from_env)
    }
}

impl Extension for Crm {
    fn init<'a>(&'a self, records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            store::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            quality::events::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            leads::nearby::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            leads::meetings::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            sales::ensure_indexes(records)
                .await
                .map_err(|e| e.message)?;
            leads::due::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            leads::people::ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())?;
            leads::calling::LINE
                .ensure_indexes(&records.db)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        routes::router(self.clone())
            .merge(quality::routes::router(self.clone()))
            .merge(leads::router())
            .merge(sales::router())
            .merge(templates::router())
            .merge(data::router())
            .merge(research::router(self.clone()))
            .merge(tools::router(self.clone()))
    }

    fn mcp_tools(self: Arc<Self>) -> Vec<portal_engine::mcp::McpTool> {
        let mut tools = Vec::new();
        tools.extend(leads::mcp::tools());
        tools.extend(sales::convert::mcp_tools());
        tools.extend(quality::mcp::tools(self.clone()));
        tools.extend(templates::mcp_tools());
        tools.extend(data::mcp_tools());
        tools.extend(research::mcp_tools(self.clone()));
        tools.extend(crate::tools::mcp_tools(self.clone()));
        tools
    }

    fn jobs(self: Arc<Self>) -> Vec<portal_engine::jobs::JobKind> {
        let mut kinds = Vec::new();
        kinds.extend(leads::jobs());
        kinds.push(quality::recalc::kind(self.clone()));
        kinds.push(research::discovery::kind(self.clone()));
        kinds.push(tools::email::kind(self.clone()));
        kinds
    }

    /// Places and web searches, and email checks, through the organization's connections in Integrations.
    fn lookups(&self) -> bool {
        true
    }

    fn ai_prompts(&self) -> Vec<portal_engine::ai::PromptDef> {
        let mut prompts = Vec::new();
        prompts.extend(leads::ai_prompts());
        prompts.extend(templates::prompts());
        prompts.extend(research::prompts());
        prompts
    }

    fn public_routes(self: Arc<Self>) -> axum::Router<portal_engine::http::AppState> {
        templates::public_router().merge(leads::public_router())
    }

    fn geo_modules(&self) -> Vec<String> {
        leads::geo_modules()
    }

    fn mail_outbox(&self) -> Option<portal_engine::mail::MailOutbox> {
        Some(leads::mail_outbox())
    }

    /// Calls ringing at the organization's number, and Integrations' answers to the CRM's questions (calling tokens,
    /// AI calls).
    /// Marketing's social inbox and the forms of Website and Marketing, mirrored for a lead's Social chats and Form
    /// responses; the people Marketing passes on from a chat; who became a partner in Admin and what was decided after a meeting in Bookings; emails to the connected inboxes, for the communication log.
    /// The meetings the Note Taker records about leads, its answers to the CRM's requests, and the team members,
    /// members and customers other portals tell of, for "Already a member or customer".
    fn bindings(&self) -> Vec<String> {
        let mut all = vec![
            leads::social::INBOX_EVENTS.to_owned(),
            leads::social::FORM_EVENTS.to_owned(),
            leads::campaigns::EVENTS.to_owned(),
            leads::comms::CALL_EVENTS.to_owned(),
            leads::inbound::MAIL_EVENT.to_owned(),
            leads::inbound::FORM_EVENTS.to_owned(),
            leads::chats::EVENT.to_owned(),
            leads::chat_customers::EVENT.to_owned(),
            leads::joined::EVENT.to_owned(),
            leads::joined::VISITS.to_owned(),
            leads::visits::EVENT.to_owned(),
            leads::whatsapp::EVENT.to_owned(),
            leads::whatsapp::TEMPLATE_EVENTS.to_owned(),
            leads::calling::INBOUND.to_owned(),
            leads::call_routing::ENDED.to_owned(),
            portal_engine::asks::HEARD.to_owned(),
            sales::DEAL_EVENTS.to_owned(),
            templates::apps::EVENTS.to_owned(),
        ];
        all.extend(sales::touches::EVENTS.map(str::to_owned));
        all.extend(leads::meetings::EVENTS.map(str::to_owned));
        all.extend(leads::people::events());
        all
    }

    fn before_write<'a>(
        &'a self,
        records: &'a Records,
        draft: &'a mut portal_engine::extension::Draft,
    ) -> BoxFuture<'a, portal_engine::error::ApiResult<()>> {
        Box::pin(sales::before_write(records, draft))
    }

    fn on_event<'a>(
        &'a self,
        records: &'a Records,
        ev: &'a portal_engine::events::Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            sales::on_event(records, ev).await?;
            leads::social::on_event(records, ev).await?;
            leads::campaigns::on_event(records, ev).await?;
            leads::comms::on_event(records, ev).await?;
            leads::chats::on_event(records, ev).await?;
            leads::chat_customers::on_event(records, ev).await?;
            leads::joined::on_event(records, ev).await?;
            leads::visits::on_event(records, ev).await?;
            leads::meetings::on_event(records, ev).await?;
            leads::people::on_event(records, ev).await?;
            leads::whatsapp::on_event(records, ev).await?;
            leads::calling::on_event(records, ev).await?;
            leads::call_routing::on_event(records, ev).await?;
            leads::calling::LINE.heard(records, ev).await?;
            leads::inbound::on_event(records, ev).await?;
            templates::apps::on_event(records, ev).await
        })
    }

    fn csp(&self) -> Option<&'static str> {
        Some(leads::website::CSP)
    }

    fn public_pages(self: Arc<Self>) -> Vec<portal_engine::links::PublicPage> {
        vec![
            leads::surveys::public_page(),
            leads::open_surveys::public_page(),
        ]
    }

    fn media(&self) -> Vec<portal_engine::media::MediaSpec> {
        vec![leads::media::spec()]
    }

    fn senders(self: Arc<Self>) -> Vec<portal_engine::sender::SenderKind> {
        leads::senders()
    }

    fn schedules(self: Arc<Self>) -> Vec<portal_engine::schedule::Schedule> {
        let mut all = leads::schedules();
        all.push(research::repeat::schedule(self));
        all
    }
}

const DEFINITION: &str = include_str!("../../portal.json");

fn main() -> ExitCode {
    let dns = std::env::var("CRM_DNS_URL").unwrap_or_else(|_| DNS_URL.to_owned());
    portal_engine::run_with(DEFINITION, Some(Arc::new(Crm::new(dns))))
}
