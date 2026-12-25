//! The CRM on the phone: the screens of the shared DashApp phone app as server-driven UI (`sdui/README.md`), and the
//! few routes under `crm/phone/` their forms and lists call where the web's own routes take more than a phone form
//! sends. Everything reads and writes through the functions the web pages use.
//!
//! `GET /api/o/{org}/crm/screens/{route}`: `home`, `leads`, `lead/{id}`, `lead/{id}/edit|call|email|note`,
//! `lead/{id}/quality|ask|whatsapp|files|surveys|social|website|nearby`, `lead/{id}/note/{note}`, `lead-new[/{phone}]`,
//! `leads-many[/{words}]`, `leads-import`, `search`, `dial`, `ask`, `sends`, `send/{id}`, `reminders`, `reminder/{id}`, `reminder-new[/{lead}]`, `calendar[/{month}]`,
//! `meeting/{id}`, `meeting-new/{lead}`, `dashboard[/{days}]`, `more`, `records/{module}`, `record/{module}/{id}[/edit]`,
//! `record-new/{module}`. A route starting with `notetaker` is the AI portal's (the app asks it there).

mod desk;
mod desk_writes;
mod lead;
mod lead_forms;
mod lead_more;
mod meeting;
mod records;
#[cfg(test)]
mod tests;
mod today;
mod writes;

use crate::leads::notes::Author;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use dashapp_sdui::form::Form;
use dashapp_sdui::ui::{button, link};
use dashapp_sdui::{Action, Condition, Node, signal, tone};
use portal_engine::clock::Clock;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::Records;
use serde_json::Value;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/crm/screens/{*route}", get(screen))
        .merge(writes::router())
}

/// Who holds the phone, and where.
struct Page<'a> {
    state: &'a AppState,
    headers: &'a HeaderMap,
    records: &'a Records,
    org: &'a str,
    who: Author,
    /// Whether they may open the AI portal, where the Note Taker is.
    notetaker: bool,
    clock: Clock<'a>,
}

impl<'a> Page<'a> {
    async fn of(state: &'a AppState, headers: &'a HeaderMap, org: &'a str) -> ApiResult<Self> {
        let (user, access) = state.org(headers, org).await?;
        Ok(Self {
            state,
            headers,
            records: &state.records,
            org,
            notetaker: user.admin || access.portals.iter().any(|p| p == "ai"),
            who: Author {
                manager: user.admin || matches!(access.role.as_str(), "owner" | "admin"),
                name: user.name,
                email: user.email,
            },
            clock: Clock::of(&state.records, org).await?,
        })
    }

    fn api(&self, path: &str) -> String {
        format!("/api/o/{}/crm/{path}", self.org)
    }

    /// The people of the team as choices, nobody first.
    async fn team(&self) -> ApiResult<Vec<(String, String)>> {
        let all = self
            .records
            .staff()
            .search(self.org, None, &[], 50)
            .await?
            .into_iter()
            .map(|s| (s.email, s.name));
        Ok(blank("Nobody").into_iter().chain(all).collect())
    }
}

async fn screen(
    State(st): State<AppState>,
    h: HeaderMap,
    Path((org, route)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let p = Page::of(&st, &h, &org).await?;
    let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
    let shown = match parts.as_slice() {
        ["home"] => p.home().await?,
        ["leads"] => p.leads().await?,
        ["lead", id] => p.lead(id).await?,
        ["lead", id, "edit"] => p.lead_form(Some(id), "").await?,
        ["lead", id, "call"] => p.call_form(id).await?,
        ["lead", id, "email"] => p.email_form(id).await?,
        ["lead", id, "note"] => p.note_form(id, None).await?,
        ["lead", id, "note", note] => p.note_form(id, Some(note)).await?,
        ["lead", id, "quality"] => p.lead_quality(id).await?,
        ["lead", id, "ask"] => p.lead_ask(id).await?,
        ["lead", id, "whatsapp"] => p.lead_whatsapp(id).await?,
        ["lead", id, "whatsapp", name, language] => p.whatsapp_template(id, name, language).await?,
        ["lead", id, "files"] => p.lead_files(id).await?,
        ["lead", id, "surveys"] => p.lead_surveys(id).await?,
        ["lead", id, "social"] => p.lead_social(id).await?,
        ["lead", id, "social", chat] => p.lead_social_chat(id, chat).await?,
        ["lead", id, "website"] => p.lead_website(id).await?,
        ["lead", id, "website", page] => p.lead_website_page(id, page).await?,
        ["lead", id, "nearby"] => p.lead_nearby(id, "5").await?,
        ["lead", id, "nearby", km] => p.lead_nearby(id, km).await?,
        ["lead-new"] => p.lead_form(None, "").await?,
        ["lead-new", phone] => p.lead_form(None, phone).await?,
        ["leads-many"] => p.many("").await?,
        ["leads-many", words] => p.many(words).await?,
        ["leads-import"] => p.import_form(),
        ["search"] => p.search(),
        ["dial"] => p.dial(),
        ["ask"] => p.ask_all().await?,
        ["sends"] => p.sends().await?,
        ["send", id] => p.send_page(id).await?,
        ["reminders"] => p.reminders().await?,
        ["reminder", id] => p.reminder_form(Some(id), None).await?,
        ["reminder-new"] => p.reminder_form(None, None).await?,
        ["reminder-new", lead] => p.reminder_form(None, Some(lead)).await?,
        ["calendar"] => p.calendar(None).await?,
        ["calendar", month] => p.calendar(Some(month)).await?,
        ["meeting", id] => p.meeting(id).await?,
        ["meeting-new", lead] => p.meeting_form(lead).await?,
        ["dashboard"] => p.dashboard("30").await?,
        ["dashboard", days] => p.dashboard(days).await?,
        ["more"] => p.more().await?,
        ["records", module] => p.records_of(module).await?,
        ["record", module, id] => p.record(module, id).await?,
        ["record", module, id, "edit"] => p.record_form(module, Some(id)).await?,
        ["record-new", module] => p.record_form(module, None).await?,
        _ => return Err(ApiError::not_found("No such screen.")),
    };
    shown
        .checked()
        .map(Json)
        .map_err(|e| ApiError::internal(&e))
}

/* ------------------------------------------ small parts of the screens ------------------------------------------ */

/// A text of a JSON answer; empty when there is none.
fn s<'v>(v: &'v Value, key: &str) -> &'v str {
    v[key].as_str().unwrap_or_default()
}

fn list<'v>(v: &'v Value, key: &str) -> &'v [Value] {
    v[key].as_array().map_or(&[], Vec::as_slice)
}

fn count(v: &Value) -> String {
    v.as_u64().unwrap_or(0).to_string()
}

/// A stage's colour as the phone app's themes have them.
fn stage_tone(name: &str) -> &str {
    match name {
        "primary" => tone::ACCENT,
        tone::ACCENT | tone::INFO | tone::SUCCESS | tone::WARNING | tone::ERROR => name,
        _ => tone::NEUTRAL,
    }
}

/// The first choice of a list where nothing need be picked.
fn blank(label: &str) -> Vec<(String, String)> {
    vec![(String::new(), label.to_owned())]
}

/// `{ value, label }` options of an answer as choices.
fn choices(options: &Value) -> Vec<(String, String)> {
    options
        .as_array()
        .into_iter()
        .flatten()
        .map(|o| (s(o, "value").to_owned(), s(o, "label").to_owned()))
        .collect()
}

fn go(label: &str, route: String) -> Node {
    button(label, "secondary", vec![Action::navigate(route)])
}

fn goto(label: &str, route: String) -> Node {
    link(label, vec![Action::navigate(route)])
}

/// What follows a form that was saved: the screen it came from, read again.
fn saved(said: &str) -> Vec<Action> {
    vec![Action::toast(said, tone::SUCCESS), Action::Back]
}

/// The parts that say something, with dots between.
fn joined<'t>(parts: impl IntoIterator<Item = &'t str>) -> String {
    parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Holds while the signal is one of `values`.
fn one_of(name: &str, values: &[&str]) -> Condition {
    Condition {
        signal: Some(name.to_owned()),
        op: "in".into(),
        value: Some(values.into()),
        ..Condition::default()
    }
}
