//! CRM email templates (MJML, variables, image library, attachments, test sends, the AI writer) and their settings
//! (brand library, theme, AI prompts).

pub mod ai;
pub mod apps;
mod mcp;
pub mod mjml;
mod public;
mod routes;
pub mod service;
#[cfg(test)]
mod tests;
pub mod theme;
pub mod videos;

use axum::Router;
use portal_engine::ai::PromptDef;
use portal_engine::http::AppState;
use portal_engine::mcp::McpTool;

/// The signed-in routes under `/api/o/{org}/crm/email-templates…` and `/email-settings…`.
pub fn router() -> Router<AppState> {
    routes::router()
}

/// The images emails load from mail apps, without a session.
pub fn public_router() -> Router<AppState> {
    public::router()
}

pub fn mcp_tools() -> Vec<McpTool> {
    mcp::tools()
}

pub fn prompts() -> Vec<PromptDef> {
    ai::prompts()
}
