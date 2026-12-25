//! HTTP routes (README "HTTP API"), the write guard, security headers and the web app.

use crate::aggregate::{self, ChartSpec, Series, utc_today};
use crate::auth::{Auth, User};
use crate::catalog::catalog;
use crate::config::Config;
use crate::def::{ChartType, Dir, Format, SectionKind};
use crate::error::{ApiError, ApiResult};
use crate::events::{AUDIT, EventStatus, STATS};
use crate::extension::{Draft, Via, WriteKind};
use crate::files;
use crate::records::{Actor, ListQuery, Outcome, RecordView, Records};
use crate::tenancy::{self, OrgAccess};
use crate::values::{civil_from_days, days_from_civil, parse_date};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::TryStreamExt;
use mongodb::bson::{Bson, Document, Regex, doc};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

const BODY_LIMIT: usize = 256 * 1024;
/// The largest file plus room for the multipart framing.
const UPLOAD_LIMIT: usize = files::MAX_SIZE_MB as usize * 1024 * 1024 + 64 * 1024;
const CSP: &str = "default-src 'self'; img-src 'self' data: https:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; \
connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'";

#[derive(Clone)]
pub struct AppState {
    pub records: Records,
    pub cfg: Arc<Config>,
    pub auth: Arc<Auth>,
    pub status: Arc<EventStatus>,
    /// Limits for routes anyone may call (`ratelimit`), shared by the engine and the extension.
    pub limiter: Arc<crate::ratelimit::RateLimiter>,
}

impl AppState {
    /// The ids of every portal of this system.
    pub fn portals(&self) -> Vec<String> {
        catalog().ids()
    }

    pub fn user(&self, headers: &HeaderMap) -> ApiResult<User> {
        self.auth
            .user(headers)
            .ok_or_else(|| ApiError::unauthorized(format!("{}/sso", self.cfg.superadmin_url)))
    }

    /// The signed-in person and the organization, if they may open this portal there.
    pub async fn org(&self, headers: &HeaderMap, slug: &str) -> ApiResult<(User, OrgAccess)> {
        let user = self.user(headers)?;
        let (db, portal) = (&self.records.db, &self.records.def.id);
        let access = match tenancy::access(db, &user, portal, slug, &self.portals()).await? {
            Some(access) => access,
            None => {
                let stopped = tenancy::stopped_by_plan(db, &user, portal, &self.portals()).await?;
                let plan = stopped.iter().find(|o| o.slug == slug);
                return Err(ApiError::forbidden(plan.map_or_else(
                    || "You do not have access to this organization in this portal.".into(),
                    tenancy::Stopped::message,
                )));
            }
        };
        self.records.presence.here(slug, &user.email);
        Ok((user, access))
    }

    /// The signed-in person, the organization, and the email their view of `module` is limited to: organization
    /// members see only their own records of a module with an `owner` field; owners, admins and platform admins
    /// see everything.
    pub async fn scoped(
        &self,
        headers: &HeaderMap,
        slug: &str,
        module: &str,
    ) -> ApiResult<(User, OrgAccess, Option<String>)> {
        let (user, access) = self.org(headers, slug).await?;
        let owner = module_owner(&self.records, &user, &access, module)?;
        Ok((user, access, owner))
    }

    fn has_section(&self, kind: SectionKind) -> ApiResult<()> {
        if self.records.def.sections.iter().any(|s| s.kind == kind) {
            Ok(())
        } else {
            Err(ApiError::not_found("Not available in this portal."))
        }
    }
}

/// A plain organization member (not an owner, admin, platform admin or manager of this portal by a role): limited to their own records of owned modules.
pub fn limited(user: &User, access: &OrgAccess) -> bool {
    !user.admin && access.role == "member"
}

/// May the person open `module`? Answers the email their view of it is limited to (see [`AppState::scoped`]).
pub(crate) fn module_owner(
    records: &Records,
    user: &User,
    access: &OrgAccess,
    module: &str,
) -> ApiResult<Option<String>> {
    let m = records.module(module)?;
    if !user.admin && records.def.admin_only(module) {
        return Err(ApiError::forbidden(format!(
            "{} are for the platform team only.",
            m.name
        )));
    }
    Ok((m.owner.is_some() && limited(user, access)).then(|| user.email.clone()))
}

/// Puts the viewer's email in the module's owner field (members cannot write records for someone else).
pub(crate) fn stamp_owner(
    records: &Records,
    module: &str,
    owner: Option<&str>,
    values: &mut Map<String, Value>,
) -> ApiResult<()> {
    if let (Some(field), Some(email)) = (&records.module(module)?.owner, owner) {
        values.insert(field.clone(), Value::String(email.to_owned()));
    }
    Ok(())
}

/// Refuses generic writes to a module whose records only its extension and reactions change (`"writes": "extension"`).
pub fn generic_write(records: &Records, module: &str) -> ApiResult<()> {
    let m = records.module(module)?;
    if m.generic_writes() {
        Ok(())
    } else {
        Err(ApiError::forbidden(format!(
            "{} are changed only through this portal's own actions, not the generic records API.",
            m.name
        )))
    }
}

/// The record, if it exists and the viewer may see it.
async fn visible(
    s: &AppState,
    org: &str,
    module: &str,
    id: &str,
    owner: Option<&str>,
) -> ApiResult<Option<RecordView>> {
    let m = s.records.module(module)?;
    Ok(s.records
        .get(org, module, id)
        .await?
        .filter(|r| Records::owns(m, owner, r)))
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/session", get(session))
        .route("/orgs/{org}/logo", get(logo))
        .route("/o/{org}/summary", get(summary))
        .route("/o/{org}/waiting", get(waiting))
        .route("/o/{org}/members", get(members))
        .route("/o/{org}/events", get(events))
        .route("/o/{org}/activity", get(activity))
        .route("/o/{org}/m/{module}", get(list).post(create))
        .route("/o/{org}/m/{module}/board", get(board))
        .route(
            "/o/{org}/m/{module}/{id}",
            get(read).put(update).delete(remove),
        )
        .route("/o/{org}/m/{module}/{id}/restore", post(restore))
        .route("/o/{org}/files/{id}", get(files::download))
        // Shared building blocks (README "Shared building blocks").
        .route("/o/{org}/live", get(crate::live::stream))
        .route("/o/{org}/staff", get(crate::staff::list))
        .merge(crate::internal::routes())
        .merge(crate::file_checks::routes())
        .merge(crate::bell::routes())
        .merge(crate::jobs::routes())
        .merge(crate::ai::routes())
        .merge(crate::views::routes())
        .merge(crate::changes::routes())
        .merge(crate::access::routes())
        .merge(crate::tours::routes())
        .merge(crate::bulk::routes())
        .merge(crate::imports::routes())
        .merge(crate::geo::routes())
        .merge(crate::sheets::routes())
        .merge(crate::sender::routes())
        .merge(crate::links::routes())
        .merge(crate::boards::routes())
        .merge(crate::media::routes())
        .merge(crate::setup::routes())
        .merge(crate::own_fields::routes())
        .merge(crate::screen_errors::routes())
        .merge(crate::usage::routes())
        .merge(crate::search::routes(state.clone()))
        .merge(crate::i18n::routes());
    // The page may also call the other portals (the header searches them with the person's sign-in).
    let csp = crate::search::with_origins(
        state
            .records
            .ext
            .as_ref()
            .and_then(|e| e.csp())
            .unwrap_or(CSP),
        &state.cfg,
    );
    let csp = HeaderValue::from_str(&csp).unwrap_or(HeaderValue::from_static(CSP));
    let (api, public, files_in, own_uploads, at_root) = match state.records.ext.clone() {
        Some(ext) => (
            api.merge(ext.clone().routes()),
            ext.clone().public_routes(),
            ext.clone().public_uploads(),
            ext.clone().uploads(),
            ext.root_routes(),
        ),
        None => (
            api,
            Router::new(),
            Router::new(),
            Router::new(),
            Router::new(),
        ),
    };
    // Public write routes: no write guard (they never use the session), CORS for every origin.
    let public = public
        .layer(RequestBodyLimitLayer::new(BODY_LIMIT))
        .merge(
            files_in
                .layer(DefaultBodyLimit::max(UPLOAD_LIMIT))
                .layer(RequestBodyLimitLayer::new(UPLOAD_LIMIT)),
        )
        .layer(middleware::from_fn(public_cors));
    // JSON bodies stay small; only uploads may be large.
    let uploads = Router::new()
        .route("/o/{org}/files", post(files::upload))
        .merge(crate::sheets::upload_routes())
        .merge(crate::media::upload_routes())
        .merge(crate::imports::upload_routes())
        .merge(own_uploads)
        .layer(DefaultBodyLimit::max(UPLOAD_LIMIT))
        .layer(RequestBodyLimitLayer::new(UPLOAD_LIMIT));
    let api = api
        .layer(RequestBodyLimitLayer::new(BODY_LIMIT))
        .merge(uploads)
        .fallback(|| async { ApiError::not_found("No such API route.") })
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::access::guard,
        ))
        .layer(middleware::from_fn_with_state(state.clone(), write_guard))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::sisters::open,
        ))
        .merge(public);
    let dir = state.cfg.static_dir.clone();
    let web = ServeDir::new(&dir).fallback(ServeFile::new(dir.join("index.html")));
    let errors = middleware::from_fn_with_state(state.clone(), crate::screen_errors::watch);
    Router::new()
        .route("/health", get(health))
        .merge(crate::mcp_access::routes())
        .merge(crate::brand::routes())
        .merge(at_root)
        .nest("/api", api)
        .with_state(state)
        .fallback_service(web)
        .layer(errors)
        .layer(SetResponseHeaderLayer::if_not_present(
            header::CONTENT_SECURITY_POLICY,
            csp,
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("same-origin"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(TraceLayer::new_for_http())
}

/// Writes need `x-portal-request: 1` (a header other sites cannot send without CORS) and, when the browser sends an
/// `Origin`, this portal's own origin (or a portal's, on a route opened to them: [`crate::sisters`]).
async fn write_guard(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        let h = req.headers();
        if h.get("x-portal-request").and_then(|v| v.to_str().ok()) != Some("1") {
            return ApiError::forbidden("Missing the x-portal-request header.").into_response();
        }
        if let Some(origin) = h.get(header::ORIGIN).and_then(|v| v.to_str().ok())
            && origin != state.cfg.public_origin
            && req.extensions().get::<crate::sisters::Sister>().is_none()
        {
            return ApiError::forbidden("Requests from other sites are not allowed.")
                .into_response();
        }
    }
    let mut res = next.run(req).await;
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// CORS for public write routes: any origin, no credentials, `content-type` and `x-*-key` headers; answers the
/// preflight itself.
async fn public_cors(req: Request, next: Next) -> Response {
    let preflight = req.method() == Method::OPTIONS;
    let mut res = if preflight {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(req).await
    };
    let h = res.headers_mut();
    h.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    if preflight {
        h.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, OPTIONS"),
        );
        h.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static(PUBLIC_HEADERS),
        );
        h.insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("600"),
        );
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// Request headers a public route may receive from another site.
pub const PUBLIC_HEADERS: &str = "content-type, x-analytics-key, x-api-key";

async fn health(State(s): State<AppState>) -> impl IntoResponse {
    let db = s.records.db.run_command(doc! { "ping": 1 }).await.is_ok();
    let code = if db {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (
        code,
        Json(
            json!({ "status": if db { "ok" } else { "degraded" }, "database": if db { "ok" } else { "down" }, "events": s.status.get(), "cache": s.records.cache.health(), "portal": s.records.def.id, "mode": s.records.mode.name() }),
        ),
    )
}

async fn session(State(s): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let user = s.user(&headers)?;
    crate::staff::remember(&s.records, &user).await;
    let orgs = tenancy::orgs_for(&s.records.db, &user, &s.records.def.id, &s.portals()).await?;
    let slugs: Vec<String> = orgs.iter().map(|o| o.slug.clone()).collect();
    let own = s.auth.formats(&headers);
    let languages = crate::i18n::for_session(&s.records, &user, &own, &slugs).await?;
    let brands = crate::brand::all(&s.records.db, &slugs).await?;
    let mut limits = HashMap::new();
    for slug in &slugs {
        if let Some(l) = crate::access::of(&s.records, &user, slug).await? {
            limits.insert(slug.clone(), l);
        }
    }
    let orgs: Vec<Value> = orgs
        .iter()
        .map(|o| {
            let mut v = json!(o);
            v["limits"] = json!(limits.get(&o.slug));
            v["setup"] = crate::setup::for_session(&s.records, &o.slug);
            v["i18n"] = json!(languages.get(&o.slug));
            v["brand"] = json!(brands.get(&o.slug).map(crate::brand::Brand::json));
            v
        })
        .collect();
    let apps: Vec<Value> = catalog()
        .apps
        .iter()
        .map(|a| json!({ "id": a.id, "name": a.name, "group": a.group, "summary": a.summary, "url": s.cfg.app_url(&a.id) }))
        .collect();
    Ok(Json(json!({
        "user": { "email": user.email, "name": user.name, "admin": user.admin },
        "portal": { "id": s.records.def.id, "name": s.records.def.name, "closed": s.records.mode.closed().map(|c| c.json()) },
        "orgs": orgs,
        "stopped": tenancy::stopped_by_plan(&s.records.db, &user, &s.records.def.id, &s.portals()).await?,
        "apps": apps,
        "bell": crate::bell::rings(&s.cfg),
        "superadmin": { "name": catalog().superadmin.name, "url": s.cfg.superadmin_url },
        "website": s.cfg.website_url,
        "tours": crate::tours::seen(&s.records, &user).await?,
        "logout": format!("{}/signout", s.cfg.superadmin_url),
    })))
}

async fn logo(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Response> {
    s.org(&headers, &org).await?;
    let (mime, bytes) = tenancy::logo(&s.records.db, &org)
        .await?
        .ok_or_else(|| ApiError::not_found("No logo."))?;
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "private, max-age=86400".to_owned()),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox".to_owned(),
            ),
        ],
        bytes,
    )
        .into_response())
}

#[derive(Deserialize)]
struct SummaryQuery {
    tz: Option<String>,
    today: Option<String>,
}

async fn summary(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<SummaryQuery>,
) -> ApiResult<Json<Value>> {
    let (user, access) = s.org(&headers, &org).await?;
    let tz = q.tz.unwrap_or_else(|| "UTC".into());
    let today = q.today.unwrap_or_else(utc_today);
    let viewer = limited(&user, &access).then_some(user.email.as_str());
    Ok(Json(
        aggregate::summary(&s.records, &org, &tz, &today, viewer, user.admin).await?,
    ))
}

/// How much waits on the pages of the menu that say so (`waiting` of a section): `{ section: count }`.
async fn waiting(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<SummaryQuery>,
) -> ApiResult<Json<Value>> {
    let (user, access) = s.org(&headers, &org).await?;
    let today = q.today.unwrap_or_else(utc_today);
    let viewer = limited(&user, &access).then_some(user.email.as_str());
    let open = crate::access::modules(&s.records, &user, &org).await?;
    let open = open.as_deref();
    Ok(Json(
        aggregate::waiting(&s.records, &org, &today, viewer, user.admin, open).await?,
    ))
}

pub(crate) fn page_of(q: &HashMap<String, String>) -> ApiResult<(u64, i64)> {
    let page = q
        .get("page")
        .map_or(Ok(1), |p| p.parse::<u64>())
        .map_err(|_| ApiError::bad_request("page must be a number."))?;
    let size = q
        .get("pageSize")
        .map_or(Ok(25), |p| p.parse::<i64>())
        .map_err(|_| ApiError::bad_request("pageSize must be a number."))?;
    if !crate::records::PAGE_SIZES.contains(&size) {
        return Err(ApiError::bad_request("pageSize must be 10, 25, 50 or 100."));
    }
    Ok((page.clamp(1, 10_000), size))
}

pub fn list_query(q: &HashMap<String, String>) -> ApiResult<ListQuery> {
    let (page, page_size) = page_of(q)?;
    let dir = match q.get("dir").map(String::as_str) {
        None | Some("") => None,
        Some("asc") => Some(Dir::Asc),
        Some("desc") => Some(Dir::Desc),
        Some(_) => return Err(ApiError::bad_request("dir must be asc or desc.")),
    };
    let mut filters: Vec<(String, String)> = q
        .iter()
        .filter_map(|(k, v)| {
            k.strip_prefix("f.")
                .filter(|_| !v.is_empty())
                .map(|k| (k.to_owned(), v.clone()))
        })
        .collect();
    filters.sort();
    Ok(ListQuery {
        shareable: false,
        q: q.get("q").cloned(),
        page,
        page_size,
        sort: q.get("sort").filter(|s| !s.is_empty()).cloned(),
        dir,
        filters,
        deleted: q.get("deleted").is_some_and(|d| d == "1" || d == "true"),
        owner: None,
    })
}

async fn list(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let (_, _, owner) = s.scoped(&headers, &org, &module).await?;
    let mut lq = list_query(&q)?;
    lq.owner = owner;
    let (items, total) = s.records.list(&org, &module, &lq).await?;
    Ok(Json(
        json!({ "items": items, "total": total, "page": lq.page, "pageSize": lq.page_size }),
    ))
}

async fn board(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    Query(mut q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let (_, _, owner) = s.scoped(&headers, &org, &module).await?;
    q.remove("pageSize");
    let mut lq = list_query(&q)?;
    lq.owner = owner;
    Ok(Json(
        json!({ "columns": s.records.board(&org, &module, &lq).await? }),
    ))
}

#[derive(Deserialize)]
struct WriteBody {
    values: Map<String, Value>,
    #[serde(default)]
    version: Option<i64>,
}

async fn create(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module)): Path<(String, String)>,
    Json(body): Json<WriteBody>,
) -> ApiResult<Response> {
    let (user, _, owner) = s.scoped(&headers, &org, &module).await?;
    generic_write(&s.records, &module)?;
    let mut values = body.values;
    stamp_owner(&s.records, &module, owner.as_deref(), &mut values)?;
    let values = s
        .records
        .prepare(Draft {
            org: org.clone(),
            module: module.clone(),
            via: Via::Api,
            kind: WriteKind::Create,
            actor: user.email.clone(),
            current: None,
            values,
        })
        .await?;
    let view = s
        .records
        .create(&org, &module, &values, None, &Actor::person(&user.email))
        .await?;
    let view = linked(&s, &org, &module, view).await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
}

async fn read(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let (_, _, owner) = s.scoped(&headers, &org, &module).await?;
    let view = visible(&s, &org, &module, &id, owner.as_deref())
        .await?
        .ok_or_else(|| ApiError::not_found("This record does not exist."))?;
    Ok(Json(linked(&s, &org, &module, view).await?))
}

/// A record answer, with its links (`refs`) filled in.
async fn linked(s: &AppState, org: &str, module: &str, mut view: RecordView) -> ApiResult<Value> {
    let m = s.records.module(module)?;
    s.records
        .with_refs(org, m, std::slice::from_mut(&mut view))
        .await?;
    Ok(view.json())
}

async fn outcome(s: &AppState, org: &str, module: &str, o: Outcome) -> ApiResult<Json<Value>> {
    match o {
        Outcome::Done(v) => Ok(Json(linked(s, org, module, v).await?)),
        Outcome::NotFound => Err(ApiError::not_found("This record does not exist.")),
        Outcome::Conflict(current) => {
            Err(ApiError::conflict(linked(s, org, module, current).await?))
        }
    }
}

async fn update(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
    Json(body): Json<WriteBody>,
) -> ApiResult<Json<Value>> {
    let (user, _, owner) = s.scoped(&headers, &org, &module).await?;
    generic_write(&s.records, &module)?;
    let version = body
        .version
        .ok_or_else(|| ApiError::bad_request("version is required."))?;
    let current = visible(&s, &org, &module, &id, owner.as_deref())
        .await?
        .ok_or_else(|| ApiError::not_found("This record does not exist."))?;
    let mut values = body.values;
    stamp_owner(&s.records, &module, owner.as_deref(), &mut values)?;
    // A stale form is a conflict, whatever the extension would say about it.
    if current.version == version {
        values = s
            .records
            .prepare(Draft {
                org: org.clone(),
                module: module.clone(),
                via: Via::Api,
                kind: WriteKind::Update,
                actor: user.email.clone(),
                current: Some(current),
                values,
            })
            .await?;
    }
    let o = s
        .records
        .update(
            &org,
            &module,
            &id,
            &values,
            version,
            &Actor::person(&user.email),
        )
        .await?;
    outcome(&s, &org, &module, o).await
}

/// Asks the extension about a delete or restore.
async fn may_delete(
    s: &AppState,
    org: &str,
    module: &str,
    kind: WriteKind,
    actor: &str,
    current: RecordView,
) -> ApiResult<()> {
    s.records
        .prepare(Draft {
            org: org.to_owned(),
            module: module.to_owned(),
            via: Via::Api,
            kind,
            actor: actor.to_owned(),
            values: current.values.clone(),
            current: Some(current),
        })
        .await
        .map(|_| ())
}

#[derive(Deserialize)]
struct VersionQuery {
    version: Option<i64>,
}

async fn remove(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
    Query(q): Query<VersionQuery>,
) -> ApiResult<Response> {
    let (user, _, owner) = s.scoped(&headers, &org, &module).await?;
    generic_write(&s.records, &module)?;
    let current = visible(&s, &org, &module, &id, owner.as_deref())
        .await?
        .ok_or_else(|| ApiError::not_found("This record does not exist."))?;
    may_delete(&s, &org, &module, WriteKind::Delete, &user.email, current).await?;
    match s
        .records
        .set_deleted(
            &org,
            &module,
            &id,
            true,
            q.version,
            &Actor::person(&user.email),
        )
        .await?
    {
        Outcome::Done(_) => Ok(StatusCode::NO_CONTENT.into_response()),
        o => outcome(&s, &org, &module, o)
            .await
            .map(IntoResponse::into_response),
    }
}

async fn restore(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((org, module, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let (user, _, owner) = s.scoped(&headers, &org, &module).await?;
    generic_write(&s.records, &module)?;
    let current = visible(&s, &org, &module, &id, owner.as_deref())
        .await?
        .ok_or_else(|| ApiError::not_found("This record does not exist."))?;
    may_delete(&s, &org, &module, WriteKind::Restore, &user.email, current).await?;
    let o = s
        .records
        .set_deleted(&org, &module, &id, false, None, &Actor::person(&user.email))
        .await?;
    outcome(&s, &org, &module, o).await
}

async fn members(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    s.has_section(SectionKind::Members)?;
    s.org(&headers, &org).await?;
    Ok(Json(
        json!({ "items": tenancy::members(&s.records.db, &org).await? }),
    ))
}

async fn events(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    s.has_section(SectionKind::Events)?;
    s.org(&headers, &org).await?;
    let (page, size) = page_of(&q)?;
    let mut and = vec![doc! { "orgId": &org }];
    if let Some(v) = q.get("source").filter(|v| !v.is_empty()) {
        and.push(doc! { "source": v });
    }
    if let Some(v) = q.get("type").map(|v| v.trim()).filter(|v| !v.is_empty()) {
        // A prefix: "crm.deals" finds crm.deals.created, .updated, …
        and.push(doc! { "type": Regex { pattern: format!("^{}", regex::escape(v)), options: String::new() } });
    }
    if let Some(text) = q.get("q").map(|t| t.trim()).filter(|t| !t.is_empty()) {
        let re = Regex {
            pattern: regex::escape(&text.chars().take(100).collect::<String>()),
            options: "i".into(),
        };
        and.push(
            doc! { "$or": [{ "title": re.clone() }, { "actor": re.clone() }, { "type": re }] },
        );
    }
    let filter = doc! { "$and": and };
    let coll = s.records.db.collection::<Document>(AUDIT);
    let total = coll.count_documents(filter.clone()).await?;
    #[allow(clippy::cast_sign_loss)]
    let rows: Vec<Document> = coll
        .find(filter)
        .sort(doc! { "occurredAt": -1, "_id": -1 })
        .skip((page - 1) * size as u64)
        .limit(size)
        .await?
        .try_collect()
        .await?;
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.get_str("_id").unwrap_or_default(), "type": r.get_str("type").unwrap_or_default(),
                "source": r.get_str("source").unwrap_or_default(), "actor": r.get_str("actor").unwrap_or_default(),
                "occurredAt": r.get_datetime("occurredAt").ok().and_then(|d| d.try_to_rfc3339_string().ok()),
                "title": r.get_str("title").unwrap_or_default(),
                "data": r.get("data").cloned().unwrap_or(Bson::Null).into_relaxed_extjson(),
            })
        })
        .collect();
    Ok(Json(
        json!({ "items": items, "total": total, "page": page, "pageSize": size }),
    ))
}

fn source_name(source: &str) -> String {
    if source == "superadmin" {
        catalog().superadmin.name.clone()
    } else {
        catalog()
            .app(source)
            .map_or_else(|| source.to_owned(), |a| a.name.clone())
    }
}

async fn activity(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    s.has_section(SectionKind::Activity)?;
    s.org(&headers, &org).await?;
    let days: i64 = q
        .get("days")
        .and_then(|d| d.parse().ok())
        .unwrap_or(30)
        .clamp(7, 90);
    let today = utc_today();
    let (y, m, d) = parse_date(&today).unwrap_or((1970, 1, 1));
    let end = days_from_civil(y, m, d);
    let labels: Vec<String> = (0..days).rev().map(|i| civil_from_days(end - i)).collect();
    let rows: Vec<Document> = s
        .records
        .db
        .collection::<Document>(STATS)
        .find(doc! { "orgId": &org, "day": { "$gte": &labels[0] } })
        .await?
        .try_collect()
        .await?;
    let count = |r: &Document| r.get_i64("count").unwrap_or(0);
    let mut per_source: HashMap<String, i64> = HashMap::new();
    let mut per_day: HashMap<String, i64> = HashMap::new();
    for r in &rows {
        *per_source
            .entry(r.get_str("source").unwrap_or_default().to_owned())
            .or_default() += count(r);
        *per_day
            .entry(r.get_str("day").unwrap_or_default().to_owned())
            .or_default() += count(r);
    }
    let mut totals: Vec<(String, i64)> = per_source.into_iter().collect();
    totals.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    #[allow(clippy::cast_precision_loss)]
    let charts = vec![
        ChartSpec {
            id: "per-day".into(),
            title: "Changes per day".into(),
            description: "Events from every portal, per day (UTC).".into(),
            kind: ChartType::Line,
            axis: "date",
            labels: labels.clone(),
            series: vec![Series {
                key: "events".into(),
                label: "Events".into(),
                data: labels
                    .iter()
                    .map(|d| *per_day.get(d).unwrap_or(&0) as f64)
                    .collect(),
            }],
            format: Format::Number,
            currency: None,
        },
        ChartSpec {
            id: "per-portal".into(),
            title: "Changes per portal".into(),
            description: format!("Events per portal in the last {days} days."),
            kind: ChartType::Bar,
            axis: "category",
            labels: totals.iter().map(|(s, _)| source_name(s)).collect(),
            series: vec![Series {
                key: "events".into(),
                label: "Events".into(),
                data: totals.iter().map(|(_, c)| *c as f64).collect(),
            }],
            format: Format::Number,
            currency: None,
        },
    ];
    let totals: Vec<Value> = totals
        .iter()
        .map(|(s, c)| json!({ "source": s, "name": source_name(s), "count": c }))
        .collect();
    Ok(Json(json!({ "charts": charts, "totals": totals })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn parses_list_queries() {
        let lq = list_query(&q(&[
            ("q", "acme"),
            ("page", "2"),
            ("pageSize", "50"),
            ("sort", "value"),
            ("dir", "desc"),
            ("f.stage", "won"),
            ("f.empty", ""),
            ("deleted", "1"),
        ]))
        .unwrap();
        assert_eq!((lq.page, lq.page_size, lq.deleted), (2, 50, true));
        assert_eq!(lq.filters, vec![("stage".to_owned(), "won".to_owned())]);
        assert_eq!(lq.dir, Some(Dir::Desc));
        assert!(list_query(&q(&[("pageSize", "7")])).is_err());
        assert!(list_query(&q(&[("page", "x")])).is_err());
        assert!(list_query(&q(&[("dir", "up")])).is_err());
        assert_eq!(list_query(&q(&[])).unwrap().page_size, 25);
        assert_eq!(source_name("superadmin"), "Super-admin");
        assert_eq!(source_name("crm"), "CRM");
        assert_eq!(source_name("x"), "x");
    }
}
