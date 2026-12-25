//! A portal that needs more than its definition (the integrations portal) adds an [`Extension`]: extra API routes,
//! extra event bindings, its own handling of events and MCP tools of its own features. Everything else (sign-in,
//! tenancy, records, outbox, the generic MCP tools) stays the engine's.
//!
//! An extension also turns on the engine's shared building blocks (README "Shared building blocks"): background
//! [`jobs`](crate::jobs), [`schedules`](crate::schedule), [`AI prompts`](crate::ai), a [`mail outbox`](crate::mail),
//! [`located modules`](crate::geo), [`throttled senders`](crate::sender), [`public token pages`](crate::links) and
//! [`image groups`](crate::media). The engine reads them once at startup ([`Hooks::build`]); a bad one stops the
//! portal with an error naming it, like a bad MCP tool does.

use crate::ai::PromptDef;
use crate::boards::Board;
use crate::def::PortalDef;
use crate::error::ApiResult;
use crate::events::Envelope;
use crate::http::AppState;
use crate::jobs::JobKind;
use crate::links::PublicPage;
use crate::mail::MailOutbox;
use crate::mcp::McpTool;
use crate::media::MediaSpec;
use crate::records::{RecordView, Records};
use crate::schedule::Schedule;
use crate::sender::SenderKind;
use axum::Router;
use serde_json::{Map, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Where a write that [`Extension::before_write`] looks at came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// The generic module API: a person in the portal, or their own AI app over MCP.
    Api,
    /// The generic MCP write tools with the operator's token. A person's AI app writes as [`Via::Api`]: the same
    /// rules as that person in the portal.
    Mcp,
    /// A reaction to another portal's event.
    Reaction,
    /// A step of a workflow, for the person it runs as (`record_actions`). Hold it to the rules of a person.
    Workflow,
}

/// What the write does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteKind {
    Create,
    Update,
    Delete,
    Restore,
}

/// A write about to happen outside the extension's own routes.
#[derive(Debug, Clone)]
pub struct Draft {
    pub org: String,
    pub module: String,
    pub via: Via,
    pub kind: WriteKind,
    /// Who writes.
    pub actor: String,
    /// The record as it is now (None when it is created).
    pub current: Option<RecordView>,
    /// What will be saved, before it is checked; change it to save something else (create and update only).
    pub values: Map<String, Value>,
}

impl Draft {
    /// The text of a value about to be saved ("" when absent).
    pub fn text(&self, key: &str) -> &str {
        self.values
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    /// The text of a value as it is now ("" when absent or created).
    pub fn was(&self, key: &str) -> &str {
        self.current
            .as_ref()
            .and_then(|c| c.values.get(key))
            .and_then(Value::as_str)
            .unwrap_or_default()
    }
}

pub trait Extension: Send + Sync + 'static {
    /// Runs once MongoDB is ready (indexes, migrations).
    fn init<'a>(&'a self, _records: &'a Records) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    /// More routing keys for this portal's queue.
    fn bindings(&self) -> Vec<String> {
        Vec::new()
    }

    /// Whether this portal answers the organization's customers: it then knows who is signed in ([`crate::customer`]).
    fn customers(&self) -> bool {
        false
    }

    /// Every write of the generic module API, the generic MCP tools, the reactions and workflows, before it is checked and
    /// saved: change `draft.values`, or answer an error to refuse it (a reaction logs the reason and skips).
    /// The extension's own calls to [`Records`] do not come through here.
    fn before_write<'a>(
        &'a self,
        _records: &'a Records,
        _draft: &'a mut Draft,
    ) -> BoxFuture<'a, ApiResult<()>> {
        Box::pin(async { Ok(()) })
    }

    /// Every event, after tenancy and reactions. An error sends the event to the dead-letter queue.
    fn on_event<'a>(
        &'a self,
        _records: &'a Records,
        _ev: &'a Envelope,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    /// A Content-Security-Policy that replaces the engine's strict default, for pages that load outside images or scripts.
    fn csp(&self) -> Option<&'static str> {
        None
    }

    /// Routes under `/api`, behind the same write guard (x-portal-request header, own origin) as the engine's.
    fn routes(self: Arc<Self>) -> Router<AppState> {
        Router::new()
    }

    /// Parts of the API that the pages of the organization's other portals may use with the person's sign-in, such as
    /// `assistant/questions`: paths after `/o/{org}/`, with everything under them, for GET and POST. Every route there
    /// must decide by who is signed in alone, as it does for this portal's own page ([`crate::sisters`]).
    fn shared(&self) -> &'static [&'static str] {
        &[]
    }

    /// Routes outside `/api`, at the root of the portal's address: discovery documents under `/.well-known/`. They get
    /// no write guard, so only answer GET with public facts.
    fn root_routes(self: Arc<Self>) -> Router<AppState> {
        Router::new()
    }

    /// Public write routes under `/api` that browsers on other sites call directly (an analytics snippet, a pop-up
    /// "seen"): they skip the write guard and answer CORS for any origin, without credentials (preflight included).
    /// So they must never act on the session cookie: they authenticate with a key the caller sends, or take only
    /// anonymous input, rate limited with `AppState::limiter`. Paths must not overlap `routes`.
    fn public_routes(self: Arc<Self>) -> Router<AppState> {
        Router::new()
    }

    /// Public write routes that take whole files (under `/api/public/…`), up to the size of an upload.
    fn public_uploads(self: Arc<Self>) -> Router<AppState> {
        Router::new()
    }

    /// Signed-in routes under `/api` that take large bodies, up to the size of an upload; every other guard of
    /// [`Extension::routes`] is theirs too. Paths must not overlap `routes`.
    fn uploads(self: Arc<Self>) -> Router<AppState> {
        Router::new()
    }

    /// MCP tools of this portal's own features (a payroll run, a lead score, a refund), served at `/mcp` next to the
    /// engine's generic tools; build them with [`McpTool::read`] and [`McpTool::write`]. Called at startup: a name
    /// that is not snake_case or repeats an engine tool or another of these stops the portal with an error.
    fn mcp_tools(self: Arc<Self>) -> Vec<McpTool> {
        Vec::new()
    }

    /// Kinds of background job this portal runs ([`JobKind::new`] with a step function, or [`JobKind::manual`] for
    /// work the extension reports itself). Start one with `records.jobs().start(…)`.
    fn jobs(self: Arc<Self>) -> Vec<JobKind> {
        Vec::new()
    }

    /// Work that repeats on a clock ([`Schedule::every`]). Each tick runs on one replica only.
    fn schedules(self: Arc<Self>) -> Vec<Schedule> {
        Vec::new()
    }

    /// The portal's AI prompts, by key ([`PromptDef::system`]); `records.ai()` calls a model with them.
    fn ai_prompts(&self) -> Vec<PromptDef> {
        Vec::new()
    }

    /// Whether this portal asks outside search and checking services (`records.lookups()`).
    fn lookups(&self) -> bool {
        false
    }

    /// Whether this portal keeps what the others say they are made of (`records.definitions()`).
    fn definitions(&self) -> bool {
        false
    }

    /// The module whose records Communications sends as emails (the portal's outbox), for `records.mail()`.
    fn mail_outbox(&self) -> Option<MailOutbox> {
        None
    }

    /// Modules whose records may carry a map point (`records.geo()`, `GET /m/:module/near`).
    fn geo_modules(&self) -> Vec<String> {
        Vec::new()
    }

    /// Throttled senders ([`SenderKind::new`]): queues sent under daily and hourly caps, quiet hours and gaps.
    fn senders(self: Arc<Self>) -> Vec<SenderKind> {
        Vec::new()
    }

    /// Pages people open from a link without signing in ([`PublicPage::new`]), such as a survey.
    fn public_pages(self: Arc<Self>) -> Vec<PublicPage> {
        Vec::new()
    }

    /// Dashboards next to the overview that can be shown on a TV and shared by a link ([`Board::new`]).
    fn boards(self: Arc<Self>) -> Vec<Board> {
        Vec::new()
    }

    /// Image groups per record ([`MediaSpec::new`]), such as a lead's logos and images.
    fn media(&self) -> Vec<MediaSpec> {
        Vec::new()
    }
}

/// What the extension turned on, read once at startup and checked. `Records::hooks` holds it.
#[derive(Default)]
pub struct Hooks {
    pub(crate) jobs: Vec<JobKind>,
    /// The kinds every portal has (`bulk`).
    own_jobs: Vec<JobKind>,
    pub(crate) schedules: Vec<Schedule>,
    pub(crate) prompts: Vec<PromptDef>,
    pub(crate) mail: Option<MailOutbox>,
    pub(crate) geo: Vec<String>,
    pub(crate) senders: Vec<SenderKind>,
    pub(crate) pages: Vec<PublicPage>,
    pub(crate) media: Vec<MediaSpec>,
    pub(crate) boards: Vec<Board>,
    pub(crate) lookups: bool,
    pub(crate) definitions: bool,
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hooks")
            .field(
                "jobs",
                &self
                    .jobs
                    .iter()
                    .map(|j| j.kind.as_str())
                    .collect::<Vec<_>>(),
            )
            .field(
                "schedules",
                &self
                    .schedules
                    .iter()
                    .map(|s| s.name.as_str())
                    .collect::<Vec<_>>(),
            )
            .field(
                "prompts",
                &self
                    .prompts
                    .iter()
                    .map(|p| p.key.as_str())
                    .collect::<Vec<_>>(),
            )
            .field("geo", &self.geo)
            .finish_non_exhaustive()
    }
}

/// The jobs every portal has.
fn own_jobs() -> Vec<crate::jobs::JobKind> {
    let mut all = crate::bulk::kinds();
    all.extend(crate::imports::kinds());
    all
}

impl Hooks {
    /// Reads and checks every building block the extension turns on; the error names the one that is wrong.
    pub fn build(def: &PortalDef, ext: Option<&Arc<dyn Extension>>) -> Result<Self, String> {
        let Some(ext) = ext else {
            return Ok(Self {
                own_jobs: own_jobs(),
                prompts: crate::search::prompts(),
                ..Self::default()
            });
        };
        let mut hooks = Self {
            jobs: ext.clone().jobs(),
            own_jobs: own_jobs(),
            schedules: ext.clone().schedules(),
            prompts: {
                let mut prompts = ext.ai_prompts();
                let own: Vec<PromptDef> = crate::search::prompts()
                    .into_iter()
                    .filter(|p| !prompts.iter().any(|q| q.key == p.key))
                    .collect();
                prompts.extend(own);
                prompts
            },
            mail: ext.mail_outbox(),
            geo: ext.geo_modules(),
            senders: ext.clone().senders(),
            pages: ext.clone().public_pages(),
            media: ext.media(),
            boards: ext.clone().boards(),
            lookups: ext.lookups(),
            definitions: ext.definitions(),
        };
        let all: Vec<JobKind> = hooks.all_jobs().cloned().collect();
        crate::jobs::check(&all)?;
        crate::schedule::check(&hooks.schedules)?;
        crate::ai::check(&hooks.prompts)?;
        if let Some(m) = &hooks.mail {
            m.check(def)?;
        }
        crate::geo::check(def, &hooks.geo)?;
        crate::sender::check(&hooks.senders)?;
        crate::links::check(&hooks.pages)?;
        crate::boards::check(def, &hooks.boards)?;
        crate::media::check(def, &hooks.media)?;
        if !hooks.senders.is_empty() {
            hooks.schedules.push(crate::sender::schedule());
        }
        Ok(hooks)
    }

    /// The portal's own job kinds and the ones every portal has.
    pub(crate) fn all_jobs(&self) -> impl Iterator<Item = &JobKind> {
        self.jobs.iter().chain(&self.own_jobs)
    }

    /// The job kind named `kind`, if this portal runs it.
    pub fn job(&self, kind: &str) -> Option<&JobKind> {
        self.all_jobs().find(|j| j.kind == kind)
    }

    /// The AI prompt of `key`, if this portal has it.
    pub fn prompt(&self, key: &str) -> Option<&PromptDef> {
        self.prompts.iter().find(|p| p.key == key)
    }

    /// The sender of `kind`, if this portal has it.
    pub fn sender(&self, kind: &str) -> Option<&SenderKind> {
        self.senders.iter().find(|s| s.kind == kind)
    }

    /// The public page of `kind`, if this portal has it.
    pub fn page(&self, kind: &str) -> Option<&PublicPage> {
        self.pages.iter().find(|p| p.kind == kind)
    }

    /// The image groups of `module`, if it has any.
    pub fn media_of(&self, module: &str) -> Option<&MediaSpec> {
        self.media.iter().find(|m| m.module == module)
    }

    /// Does `module` carry map points?
    pub fn located(&self, module: &str) -> bool {
        self.geo.iter().any(|m| m == module)
    }
}

/// A name for a job kind, schedule, sender or page kind: lowercase words joined by `-` or `.`, 2 to 64 characters,
/// starting with a letter (`lead-quality-recalc`, `crm.sweep`).
pub(crate) fn valid_name(name: &str) -> bool {
    (2..=64).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && !name.ends_with(['-', '.'])
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
}

#[cfg(test)]
mod tests {
    #[test]
    fn checks_names() {
        assert!(super::valid_name("lead-quality-recalc"));
        assert!(super::valid_name("crm.sweep"));
        for bad in [
            "",
            "a",
            "Lead",
            "1st",
            "a b",
            "a_b",
            "end-",
            "x".repeat(65).as_str(),
        ] {
            assert!(!super::valid_name(bad), "{bad}");
        }
    }
}
