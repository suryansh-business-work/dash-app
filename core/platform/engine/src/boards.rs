//! Dashboards that can be shown on a TV and shared by a link (README "Boards"). Every portal has its overview as a board;
//! an extension adds its own with [`Board::new`] (`Extension::boards`). A board is headline numbers and charts, the same
//! shapes as the overview's, never records.
//!
//! A link opens one board without signing in, until it expires or is revoked, and only that board's figures. Links are
//! kept with the other personal links (`links.rs`): the token and a password only as hashes.

use crate::aggregate;
use crate::def::{PortalDef, SectionKind};
use crate::error::{ApiError, ApiResult};
use crate::events::Envelope;
use crate::extension::BoxFuture;
use crate::http::{AppState, limited};
use crate::links::{NewLink, PublicLink, token_hash};
use crate::mcp::McpTool;
use crate::ratelimit::{Limit, client_ip};
use crate::records::Records;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Document, doc};
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use subtle::ConstantTimeEq;

/// The kind of these links in `_links`.
pub const KIND: &str = "board";
/// The board every portal has.
pub const OVERVIEW: &str = "overview";
/// What one address may ask a minute, and how often it may try a password.
const OPENS: Limit = Limit::per_minute(60, 2000);
const GUESSES: Limit = Limit::per_minute(5, 60);
const MAX_DAYS: u32 = 365;
/// Rounds of SHA-256 over a password, so a stolen hash is slow to guess.
const ROUNDS: usize = 20_000;

/// What a board's figures are asked for.
#[derive(Clone)]
pub struct BoardCtx {
    pub records: Records,
    pub org: String,
    /// The time zone of who looks, and their day there (`2026-12-19`).
    pub tz: String,
    pub today: String,
}

type Figures = Arc<dyn Fn(BoardCtx) -> BoxFuture<'static, ApiResult<Value>> + Send + Sync>;

/// A dashboard of a portal (`Extension::boards`). Owners and admins open it.
#[derive(Clone)]
pub struct Board {
    /// The id of the section that shows it.
    pub id: String,
    pub name: String,
    /// How many seconds its figures are good for.
    every: u32,
    figures: Figures,
}

impl std::fmt::Debug for Board {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Board")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Board {
    /// `figures` answers `{ kpis, charts }`, as `GET /summary` does. They may be seen by anyone who gets a link, so no
    /// names and no single records.
    pub fn new<F, Fut>(id: &str, name: &str, figures: F) -> Self
    where
        F: Fn(BoardCtx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ApiResult<Value>> + Send + 'static,
    {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            every: 60,
            figures: Arc::new(move |ctx| -> BoxFuture<'static, _> { Box::pin(figures(ctx)) }),
        }
    }

    /// Screens ask again after this many seconds (60 when left out, at least 5).
    pub fn every(mut self, seconds: u32) -> Self {
        self.every = seconds.max(5);
        self
    }
}

pub(crate) fn check(def: &PortalDef, boards: &[Board]) -> Result<(), String> {
    for (i, b) in boards.iter().enumerate() {
        if b.id == OVERVIEW || boards[..i].iter().any(|o| o.id == b.id) {
            return Err(format!("board \"{}\" is declared twice", b.id));
        }
        if !def.sections.iter().any(|s| s.id == b.id) {
            return Err(format!("board \"{}\" is no section of this portal", b.id));
        }
    }
    Ok(())
}

/// The overview, when this portal has figures there.
fn overview(def: &PortalDef) -> Option<Board> {
    let section = def
        .sections
        .iter()
        .find(|s| s.kind == SectionKind::Overview)?;
    if def.kpis.is_empty() && def.widgets.is_empty() {
        return None;
    }
    Some(Board::new(OVERVIEW, &section.label, |c| async move {
        aggregate::summary(&c.records, &c.org, &c.tz, &c.today, None, false).await
    }))
}

fn all(records: &Records) -> Vec<Board> {
    let own = records.hooks.boards.iter().cloned();
    overview(&records.def).into_iter().chain(own).collect()
}

fn find(records: &Records, id: &str) -> ApiResult<Board> {
    let mut boards = all(records).into_iter();
    boards
        .find(|b| b.id == id)
        .ok_or_else(|| ApiError::not_found("This portal has no such dashboard."))
}

impl Board {
    async fn read(&self, ctx: BoardCtx) -> ApiResult<Value> {
        let figures = (self.figures)(ctx).await?;
        // Only what a board shows, whatever else the portal answered.
        Ok(
            json!({ "id": self.id, "name": self.name, "every": self.every,
            "kpis": figures["kpis"], "charts": figures["charts"] }),
        )
    }
}

/// When the one who looks says nothing about their day: the organization's.
#[derive(Debug, Default, Deserialize)]
struct Where {
    tz: Option<String>,
    today: Option<String>,
}

async fn ctx(records: &Records, org: &str, at: Where) -> ApiResult<BoardCtx> {
    let tz = at.tz.unwrap_or_else(|| "UTC".into());
    if !aggregate::valid_tz(&tz) {
        return Err(ApiError::bad_request("Unknown time zone."));
    }
    let today = match at.today {
        Some(day) if crate::values::parse_date(&day).is_some() => day,
        Some(_) => return Err(ApiError::bad_request("today must be YYYY-MM-DD.")),
        None => records.today(org).await,
    };
    Ok(BoardCtx {
        records: records.clone(),
        org: org.to_owned(),
        tz,
        today,
    })
}

// ---- Links ----

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Ask {
    /// What the link is for, so it can be found and revoked later ("TV in the lobby").
    label: String,
    /// After how many days it stops working, 1 to 365.
    days: u32,
    /// A password whoever opens it must give, 8 characters or more; none when left out.
    #[serde(default)]
    password: Option<String>,
}

fn stretched(password: &str, salt: &str) -> String {
    let mut sum = Sha256::digest(format!("{salt}|{password}").as_bytes());
    for _ in 0..ROUNDS {
        let mut next = Sha256::new();
        next.update(salt.as_bytes());
        next.update(sum);
        sum = next.finalize();
    }
    format!("{salt}|{}", token_hash(&format!("{sum:x?}")))
}

fn same(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

/// What a page that gave the right password shows from then on.
fn pass(link: &str, stored: &str) -> String {
    token_hash(&format!("{link}|{stored}"))
}

fn view(link: &PublicLink, data: &Value) -> Value {
    let mut v = json!(link);
    v["label"] = data["label"].clone();
    v["locked"] = json!(data["password"].is_string());
    v
}

async fn tell(records: &Records, org: &str, by: &str, link: &PublicLink, what: &str) {
    if !records.events {
        return;
    }
    let me = &records.def.id;
    let data = json!({ "id": link.id, "title": link.subject, "board": link.subject, "expiresAt": link.expires_at });
    let ev = Envelope::new(&format!("{me}.board-links.{what}"), me, org, by, 0, data);
    if let Err(e) = crate::i18n::queue(records, &ev).await {
        tracing::warn!(error = %e, "telling about a dashboard link failed");
    }
}

async fn share(records: &Records, org: &str, board: &str, by: &str, ask: Ask) -> ApiResult<Value> {
    let board = find(records, board)?;
    let label = ask.label.trim();
    let mut wrong = crate::values::FieldErrors::new();
    if !(2..=80).contains(&label.chars().count()) {
        wrong.insert("label".into(), "Use 2 to 80 characters.".into());
    }
    if !(1..=MAX_DAYS).contains(&ask.days) {
        wrong.insert("days".into(), "Choose 1 to 365 days.".into());
    }
    let password = ask.password.filter(|p| !p.is_empty());
    if password
        .as_ref()
        .is_some_and(|p| !(8..=200).contains(&p.chars().count()))
    {
        wrong.insert("password".into(), "Use 8 characters or more.".into());
    }
    if !wrong.is_empty() {
        return Err(ApiError::invalid(wrong));
    }
    let stored = password.map(|p| stretched(&p, &crate::seal::token(16)));
    let data = json!({ "label": label, "password": stored });
    let new = NewLink::new(KIND, &board.id, by)
        .data(data.clone())
        .expires_in(Duration::from_secs(u64::from(ask.days) * 86_400));
    let link = records.links().insert(org, new, "shared").await?;
    tell(records, org, by, &link, "created").await;
    Ok(view(&link, &data))
}

async fn links(records: &Records, org: &str, board: &str) -> ApiResult<Value> {
    find(records, board)?;
    let rows = records.links().rows(org, Some(KIND), Some(board)).await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|d| view(&PublicLink::from_doc(d), &crate::links::data_of(d)))
        .collect();
    Ok(json!({ "items": items }))
}

async fn revoke(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<Value> {
    let ours = doc! { "_id": id, "orgId": org, "kind": KIND };
    if records.links().coll().find_one(ours).await?.is_none() {
        return Err(ApiError::not_found("This link does not exist."));
    }
    let link = records.links().revoke(org, id).await?;
    tell(records, org, by, &link, "deleted").await;
    Ok(json!(link))
}

// ---- Routes ----

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/o/{org}/boards/{id}", get(open))
        .route("/o/{org}/boards/{id}/links", get(list).post(create))
        .route("/o/{org}/boards/{id}/links/{link}/revoke", post(stop))
        .route("/shared/{token}", post(shared))
}

async fn manager(s: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<String> {
    let (user, access) = s.org(headers, org).await?;
    if limited(&user, &access) {
        return Err(ApiError::forbidden(
            "Only organization owners and admins can do this.",
        ));
    }
    Ok(user.email)
}

async fn open(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Query(at): Query<Where>,
) -> ApiResult<Json<Value>> {
    let (user, access) = s.org(&headers, &org).await?;
    let board = find(&s.records, &id)?;
    let ctx = ctx(&s.records, &org, at).await?;
    let own = limited(&user, &access);
    if own && id != OVERVIEW {
        return Err(ApiError::forbidden(
            "Only organization owners and admins can open this dashboard.",
        ));
    }
    let mut v = if own {
        // A member's overview counts their own records where records have an owner, as on the page.
        let me = Some(user.email.as_str());
        let mut v = aggregate::summary(&s.records, &org, &ctx.tz, &ctx.today, me, false).await?;
        v["id"] = json!(board.id);
        v["name"] = json!(board.name);
        v["every"] = json!(board.every);
        v
    } else {
        board.read(ctx).await?
    };
    v["at"] = json!(now());
    Ok(Json(v))
}

fn now() -> String {
    crate::values::stamp(mongodb::bson::DateTime::now())
}

async fn list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    manager(&s, &headers, &org).await?;
    links(&s.records, &org, &id).await.map(Json)
}

async fn create(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(ask): Json<Ask>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let by = manager(&s, &headers, &org).await?;
    let made = share(&s.records, &org, &id, &by, ask).await?;
    Ok((StatusCode::CREATED, Json(made)))
}

async fn stop(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, _, link)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let by = manager(&s, &headers, &org).await?;
    revoke(&s.records, &org, &link, &by).await.map(Json)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Open {
    password: Option<String>,
    /// What the answer to the right password gave (`pass`).
    pass: Option<String>,
    /// The page only refreshes its figures.
    again: bool,
    tz: Option<String>,
    today: Option<String>,
}

/// `POST /api/shared/:token`: the board behind a link, for anyone who has it. 404, 410 when it no longer works, and 423
/// `{ locked: true }` while it needs a password.
async fn shared(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(token): Path<String>,
    Json(ask): Json<Open>,
) -> ApiResult<Response> {
    let ip = client_ip(&headers);
    let records = &s.records;
    let missing = || ApiError::not_found("This link does not exist.");
    s.limiter.check("shared", ip.as_deref(), "-", OPENS)?;
    let row = records.links().find(&token).await?.ok_or_else(missing)?;
    if row.get_str("kind") != Ok(KIND) {
        return Err(missing());
    }
    let org = row.get_str("orgId").unwrap_or_default();
    let here = doc! { "_id": org, "status": { "$in": ["active", null] } };
    let orgs = records.db.collection::<Document>(crate::tenancy::ORGS);
    let found = orgs.find_one(here).await?.ok_or_else(missing)?;
    let link = PublicLink::from_doc(&row);
    if link.status != "active" {
        return Ok(crate::links::gone(&link.status, &Value::Null));
    }
    let board = find(records, &link.subject)?;
    let data = crate::links::data_of(&row);
    let mut key = None;
    if let Some(stored) = data["password"].as_str() {
        let good = pass(&link.id, stored);
        let salt = stored.split('|').next().unwrap_or_default();
        // Before the password is looked at: once there were too many, the right one does not get in either.
        if ask.pass.is_none() && ask.password.is_some() {
            s.limiter
                .check(&format!("locked:{}", link.id), ip.as_deref(), org, GUESSES)?;
        }
        let right = match (&ask.pass, &ask.password) {
            (Some(p), _) => same(p, &good),
            (None, Some(p)) if p.chars().count() <= 200 => same(&stretched(p, salt), stored),
            _ => false,
        };
        if !right {
            let mut told = json!({ "error": "Enter the password of this link.", "locked": true });
            if ask.password.is_some() {
                told["error"] = json!("This password is not right.");
            }
            return Ok((StatusCode::LOCKED, Json(told)).into_response());
        }
        key = Some(good);
    }
    if !ask.again {
        records.links().opened(&link.id).await?;
    }
    let at = Where {
        tz: ask.tz,
        today: ask.today,
    };
    let mut v = board.read(ctx(records, org, at).await?).await?;
    let mine = [org.to_owned()];
    let brands = crate::brand::all(&records.db, &mine).await?;
    let mut brand = json!(brands.get(org).map(crate::brand::Brand::json));
    for private in ["supportEmail", "supportPhone", "emailFooter"] {
        if brand.is_object() {
            brand[private] = json!("");
        }
    }
    v["org"] = json!({ "name": found.get_str("name").unwrap_or_default(), "brand": brand });
    v["expiresAt"] = json!(link.expires_at);
    v["pass"] = json!(key);
    v["at"] = json!(now());
    Ok(Json(v).into_response())
}

// ---- AI apps ----

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Debug, Deserialize, JsonSchema)]
struct BoardArgs {
    /// The dashboard's id, from `list_live_dashboards`.
    dashboard: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ShareArgs {
    /// The dashboard's id, from `list_live_dashboards`.
    dashboard: String,
    #[serde(flatten)]
    ask: Ask,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct LinkArgs {
    /// The link's id, from `list_dashboard_links`.
    link: String,
}

pub(crate) fn mcp_tools() -> Vec<McpTool> {
    vec![
        McpTool::read(
            "list_live_dashboards",
            "The dashboards of this portal that can be shown on a TV or shared by a link.",
            |call, _: NoArgs| async move {
                let boards = all(&call.state.records);
                let row = |b: &Board| json!({ "id": b.id, "name": b.name });
                Ok(json!({ "items": boards.iter().map(row).collect::<Vec<_>>() }))
            },
        ),
        McpTool::read(
            "get_live_dashboard",
            "The figures of one dashboard now: headline numbers and charts.",
            |call, a: BoardArgs| async move {
                let records = &call.state.records;
                let ctx = ctx(records, &call.org, Where::default()).await?;
                find(records, &a.dashboard)?.read(ctx).await
            },
        ),
        McpTool::read(
            "list_dashboard_links",
            "Who may see a dashboard by link: what each link is for, when it ends, how often it was opened.",
            |call, a: BoardArgs| async move {
                links(&call.state.records, &call.org, &a.dashboard).await
            },
        ),
        McpTool::write(
            "share_dashboard",
            "Make a link that opens one dashboard without signing in, until it ends or is revoked. Anyone with the link \
             sees its figures. The link is shown once: give it to the user.",
            |call, a: ShareArgs| async move {
                let by = &call.actor.email;
                share(&call.state.records, &call.org, &a.dashboard, by, a.ask).await
            },
        )
        .confirmed(),
        McpTool::write(
            "revoke_dashboard_link",
            "Stop a dashboard link working, for everyone who has it.",
            |call, a: LinkArgs| async move {
                let by = &call.actor.email;
                revoke(&call.state.records, &call.org, &a.link, by).await
            },
        )
        .confirmed(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_kept_as_a_slow_hash_of_its_own() {
        let kept = stretched("open sesame", "salt");
        assert!(kept.starts_with("salt|") && !kept.contains("sesame"));
        assert!(same(&kept, &stretched("open sesame", "salt")));
        assert!(!same(&kept, &stretched("open sesamE", "salt")));
        assert_ne!(
            kept.trim_start_matches("salt"),
            stretched("open sesame", "pepper").trim_start_matches("pepper")
        );
        assert_ne!(pass("one", &kept), pass("two", &kept));
    }
}
