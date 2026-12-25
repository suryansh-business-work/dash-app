//! The Website staff API (under /api, behind the engine's write guard): the careers and form settings (job posts and
//! applications are in `careers.rs`), the designer's drafts, publishing and versions, preview links, each site's design system and
//! code with revisions, what search engines get, duplicating pages and ordering navigation. Every route needs a member
//! of the organization; a site's design and code and a page's head code (which put script and styles on a public
//! domain) need an owner or admin. What the MCP tools (`tools.rs`) also do is a function without the request.

use crate::rules::{self, CareerSettings, Design, SiteCode, text};
use crate::store::{self, Draft, Saved, SiteState};
use crate::{
    Website, careers, domains, fonts, links, live as live_blocks, preview, seo,
    settings as form_settings, uploads, usage,
};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use portal_engine::auth::User;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::records::{Actor, Outcome, RecordView, Records};
use portal_engine::tenancy::OrgAccess;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;

pub fn router(_ext: Arc<Website>) -> Router<AppState> {
    careers::routes()
        .merge(crate::audience::routes())
        .merge(crate::banners::routes())
        .merge(crate::consent::routes())
        .merge(crate::gigs::routes())
        .merge(crate::partner_pages::routes())
        .merge(crate::captions::routes())
        .merge(crate::languages::router())
        .merge(crate::replies::routes())
        .route(
            "/o/{org}/careers/settings",
            get(settings).put(save_settings),
        )
        .route(
            "/o/{org}/forms/settings",
            get(read_form_settings).put(save_form_settings),
        )
        .route("/o/{org}/submissions/{id}/held", get(uploads::held))
        .route("/o/{org}/submissions/{id}/links", get(links::route))
        .route(
            "/o/{org}/held/{id}",
            get(uploads::download_held).delete(uploads::delete_held),
        )
        .route("/o/{org}/documents/{kind}/{id}", get(document))
        .route("/o/{org}/documents/{kind}/{id}/draft", put(save_draft))
        .route("/o/{org}/documents/pages/{id}/head", put(save_head))
        .route(
            "/o/{org}/documents/{kind}/{id}/previews",
            get(preview::all).post(preview::make),
        )
        .route("/o/{org}/previews/{id}/revoke", post(preview::revoke))
        .route("/o/{org}/documents/{kind}/{id}/versions/{n}", get(version))
        .route("/o/{org}/documents/{kind}/{id}/publish", post(publish))
        .route("/o/{org}/documents/{kind}/{id}/unpublish", post(unpublish))
        .route(
            "/o/{org}/documents/{kind}/{id}/versions/{n}/restore",
            post(restore_version),
        )
        .route("/o/{org}/pages/{id}/duplicate", post(duplicate_page))
        .route(
            "/o/{org}/sites/{id}/design",
            get(site_design).put(save_design),
        )
        .route("/o/{org}/sites/{id}/code", put(save_code))
        .route("/o/{org}/sites/{id}/domains", get(domains::list_route))
        .route(
            "/o/{org}/sites/{id}/domains/check",
            post(domains::check_route),
        )
        .route("/o/{org}/sites-overview", get(sites_overview))
        .route("/o/{org}/sites/{id}/component-uses", get(component_uses))
        .route(
            "/o/{org}/sites/{id}/search-engines",
            get(seo::search_engines),
        )
        .route(
            "/o/{org}/sites/{id}/revisions/{n}/restore",
            post(restore_revision),
        )
        .route(
            "/o/{org}/sites/{id}/settings-history",
            get(settings_history),
        )
        .route("/o/{org}/live-blocks", post(live_blocks::draw))
        .route("/o/{org}/fonts", get(fonts::list).post(fonts::add))
        .route("/o/{org}/fonts/{id}", axum::routing::delete(fonts::remove))
        .route("/o/{org}/navigation/reorder", post(reorder))
}

pub fn internal(e: &mongodb::error::Error) -> ApiError {
    ApiError::internal(e)
}

fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, message)
}

pub fn view(r: &RecordView) -> Value {
    serde_json::to_value(r).unwrap_or(Value::Null)
}

pub async fn member(
    state: &AppState,
    headers: &HeaderMap,
    org: &str,
) -> ApiResult<(User, OrgAccess)> {
    state.org(headers, org).await
}

pub fn can_manage(user: &User, access: &OrgAccess) -> bool {
    user.admin || matches!(access.role.as_str(), "owner" | "admin")
}

pub async fn manager(state: &AppState, headers: &HeaderMap, org: &str) -> ApiResult<User> {
    let (user, access) = member(state, headers, org).await?;
    if !can_manage(&user, &access) {
        return Err(ApiError::forbidden(
            "Only the organization's owners and admins can change a site's design and code.",
        ));
    }
    Ok(user)
}

/// A page of the portal in an organization: `gigs?gig=…`.
pub fn portal_page(org: &str, to: &str) -> String {
    format!(
        "{}/o/{org}/{to}",
        portal_engine::config::portal_url("website")
    )
}

/// A live (not deleted) record, or 404 with `missing`.
pub async fn live(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    missing: &str,
) -> ApiResult<RecordView> {
    records
        .get(org, module, id)
        .await?
        .filter(|r| r.deleted_at.is_none())
        .ok_or_else(|| ApiError::not_found(missing))
}

/// Writes `set` over the record's values, retrying once on a stale version (the change is ours, not the reader's).
pub async fn merge(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    set: Map<String, Value>,
    by: &str,
) -> ApiResult<RecordView> {
    for _ in 0..2 {
        let current = live(records, org, module, id, "That record no longer exists.").await?;
        let mut values = current.values.clone();
        values.extend(set.clone());
        match records
            .update(
                org,
                module,
                id,
                &values,
                current.version,
                &Actor::person(by),
            )
            .await?
        {
            Outcome::Done(v) => return Ok(v),
            Outcome::NotFound => return Err(ApiError::not_found("That record no longer exists.")),
            Outcome::Conflict(_) => {}
        }
    }
    Err(ApiError::new(
        StatusCode::CONFLICT,
        "This record was changed a moment ago. Try again.",
    ))
}

// ---- Careers ----

pub async fn career_settings(
    records: &Records,
    org: &str,
) -> ApiResult<(CareerSettings, Option<RecordView>)> {
    let all = records.all(org, "career-settings", &Map::new()).await?;
    let pick = all
        .iter()
        .find(|r| text(&r.values, "name").as_deref() == Some("default"))
        .or_else(|| all.first())
        .cloned();
    Ok((
        CareerSettings::from_values(pick.as_ref().map(|r| &r.values)),
        pick,
    ))
}

#[derive(Deserialize)]
struct ValuesBody {
    values: Map<String, Value>,
    #[serde(default)]
    version: Option<i64>,
}

/// The job's values as they are saved: checked, its address settled, the view counters never taken from the form.
pub fn job_values(
    input: &Map<String, Value>,
    current: Option<&RecordView>,
) -> ApiResult<Map<String, Value>> {
    rules::check_job(input).map_err(ApiError::invalid)?;
    let title = text(input, "title").unwrap_or_default();
    let current_slug = current.and_then(|c| text(&c.values, "slug"));
    let slug = rules::job_slug(
        text(input, "slug").as_deref(),
        current_slug.as_deref(),
        &title,
    )
    .ok_or_else(|| {
        ApiError::invalid(
            [(
                "slug".to_owned(),
                "Choose a different web address (slug) for this job".to_owned(),
            )]
            .into(),
        )
    })?;
    let mut values = input.clone();
    values.insert("slug".into(), Value::String(slug));
    for key in ["viewCount", "uniqueViewCount"] {
        values.insert(
            key.into(),
            current
                .and_then(|c| c.values.get(key))
                .cloned()
                .unwrap_or(Value::Null),
        );
    }
    if !values.contains_key("published") {
        values.insert("published".into(), Value::Bool(true));
    }
    Ok(values)
}

async fn settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let (settings, record) = career_settings(&state.records, &org).await?;
    Ok(Json(
        json!({ "settings": settings.json(), "record": record.as_ref().map(view) }),
    ))
}

async fn save_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<ValuesBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    rules::check_settings(&body.values).map_err(ApiError::invalid)?;
    let records = &state.records;
    let (_, record) = career_settings(records, &org).await?;
    let mut values = body.values.clone();
    values.insert("name".into(), Value::String("default".into()));
    let saved = match record {
        None => {
            records
                .create(
                    &org,
                    "career-settings",
                    &values,
                    None,
                    &Actor::person(&user.email),
                )
                .await?
        }
        Some(r) => {
            let mut merged = r.values.clone();
            merged.extend(values);
            match records
                .update(
                    &org,
                    "career-settings",
                    &r.id,
                    &merged,
                    body.version.unwrap_or(r.version),
                    &Actor::person(&user.email),
                )
                .await?
            {
                Outcome::Done(v) => v,
                Outcome::Conflict(c) => return Err(ApiError::conflict(view(&c))),
                Outcome::NotFound => {
                    return Err(ApiError::not_found(
                        "The settings were deleted. Reload and save again.",
                    ));
                }
            }
        }
    };
    let settings = CareerSettings::from_values(Some(&saved.values));
    Ok(Json(
        json!({ "settings": settings.json(), "record": view(&saved) }),
    ))
}

pub const NO_APPLICATION: &str = "Application not found";

// ---- Forms ----

async fn read_form_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(form_settings::read(&state.records, &org).await?))
}

async fn save_form_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<ValuesBody>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let records = &state.records;
    let saved = form_settings::save(records, &org, &body.values, body.version, &user.email);
    Ok(Json(saved.await?))
}

// ---- Designer ----

/// `pages` or `fragments`: the module a design belongs to.
pub fn design_module(kind: &str) -> ApiResult<&'static str> {
    match kind {
        "pages" => Ok("pages"),
        "fragments" => Ok("fragments"),
        _ => Err(ApiError::not_found(
            "Only pages and components have a design.",
        )),
    }
}

/// The CSS every design of a site is drawn with: its base stylesheet, tokens, fonts and own CSS.
fn site_css(s: &SiteState) -> String {
    [
        s.design.base_css.clone(),
        rules::tokens_css(&s.design.tokens),
        rules::font_css(&s.design.fonts),
        s.code.css.clone(),
    ]
    .into_iter()
    .filter(|x| !x.trim().is_empty())
    .collect::<Vec<_>>()
    .join("\n")
}

async fn document(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let (user, access) = member(&state, &headers, &org).await?;
    let module = design_module(&kind)?;
    let manages = can_manage(&user, &access);
    Ok(Json(
        design(&state.records, &org, module, &id, manages).await?,
    ))
}

/// Everything the design screen of a page or component opens with.
pub async fn design(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    manages: bool,
) -> ApiResult<Value> {
    let record = live(records, org, module, id, "Not found").await?;
    let db = &records.db;
    let d = store::load_or_new(db, org, module, id).await?;
    let versions = store::versions(db, org, module, id).await?;
    let site = text(&record.values, "site");
    let (css, fonts_href, font_urls) = match &site {
        Some(s) => {
            let st = store::site_state(db, org, s).await?;
            (
                site_css(&st),
                rules::google_fonts_href(&st.design.fonts),
                st.design.font_urls.clone(),
            )
        }
        None => (String::new(), None, Vec::new()),
    };
    // Sections of the same site that are live can be placed on this design (never the component itself).
    let sections: Vec<RecordView> = records
        .all(org, "fragments", &Map::new())
        .await?
        .into_iter()
        .filter(|f| {
            text(&f.values, "site") == site
                && text(&f.values, "kind").as_deref() == Some("section")
                && f.id != id
        })
        .collect();
    let ids: Vec<String> = sections.iter().map(|f| f.id.clone()).collect();
    let parts = store::published_parts(db, org, "fragments", &ids).await?;
    let components: Vec<Value> = sections
        .iter()
        .filter_map(|f| {
            let p = parts.get(&f.id)?;
            Some(json!({ "id": f.id, "key": text(&f.values, "key"), "name": text(&f.values, "name"), "html": p.html, "css": p.css }))
        })
        .collect();
    Ok(json!({
        "record": view(&record),
        "headHtml": d.head_html,
        "draft": d.draft,
        "published": d.published,
        "updatedAt": if d.updated_at.is_empty() { Value::Null } else { Value::String(d.updated_at.clone()) },
        "versions": versions.iter().map(|v| json!({ "version": v.version, "publishedAt": v.published_at, "publishedBy": v.published_by })).collect::<Vec<_>>(),
        "site": { "id": site, "css": format!("{}\n{css}", live_blocks::BLOCK_CSS), "fontsHref": fonts_href, "fontUrls": font_urls },
        "components": components,
        "canEditCode": manages,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftBody {
    #[serde(default)]
    pub blocks: String,
    #[serde(default)]
    pub html: String,
    #[serde(default)]
    pub css: String,
    /// Left out keeps the saved script (only owners and admins may change it).
    #[serde(default)]
    pub js: Option<String>,
    #[serde(default)]
    pub base_updated_at: Option<String>,
}

/// A save time that always moves forward, so two saves in the same millisecond still differ.
async fn next_stamp(db: &mongodb::Database, org: &str, kind: &str, id: &str) -> ApiResult<String> {
    let last = store::load(db, org, kind, id)
        .await
        .map_err(|e| internal(&e))?
        .and_then(|d| rules::instant(&d.updated_at));
    let now = rules::now_millis();
    Ok(rules::rfc3339(last.map_or(now, |l| now.max(l + 1))))
}

async fn save_draft(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind, id)): Path<(String, String, String)>,
    Json(body): Json<DraftBody>,
) -> ApiResult<Json<Value>> {
    let (user, access) = member(&state, &headers, &org).await?;
    let module = design_module(&kind)?;
    let manages = can_manage(&user, &access);
    let saved = keep_draft(
        &state.records,
        &org,
        module,
        &id,
        body,
        manages,
        &user.email,
    )
    .await?;
    Ok(Json(saved))
}

/// Saves a design's draft; `manages` lets its script change.
pub async fn keep_draft(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    body: DraftBody,
    manages: bool,
    by: &str,
) -> ApiResult<Value> {
    live(records, org, module, id, "Not found").await?;
    if body.html.len() > rules::MAX_HTML
        || body.css.len() > rules::MAX_CSS
        || body.blocks.len() > rules::MAX_HTML
    {
        return Err(refuse("This design is too large to save."));
    }
    if let Some(p) = rules::css_problem(&body.css) {
        return Err(ApiError::invalid([("css".to_owned(), p)].into()));
    }
    let db = &records.db;
    let current = store::load_or_new(db, org, module, id).await?;
    let changed = body.html != current.draft.html || body.blocks != current.draft.blocks;
    if !manages && changed && rules::is_active_design(&body.html, &body.blocks) {
        return Err(ApiError::forbidden(
            "Only the organization's owners and admins can save HTML with scripts, frames, forms, styles or event handlers.",
        ));
    }
    let js = match body.js {
        Some(js) if js != current.draft.js => {
            if !manages {
                return Err(ApiError::forbidden(
                    "Only the organization's owners and admins can change a design's script.",
                ));
            }
            if js.len() > rules::MAX_CODE {
                return Err(refuse("The script is too large."));
            }
            js
        }
        _ => current.draft.js,
    };
    let draft = Draft {
        blocks: body.blocks,
        html: body.html,
        css: body.css,
        js,
    };
    let now = next_stamp(db, org, module, id).await?;
    let base = body.base_updated_at.as_deref();
    match store::save_draft(db, org, module, id, draft, base, by, now).await? {
        Saved::Done(d) => Ok(json!({ "updatedAt": d.updated_at })),
        Saved::Stale(d) => Err(ApiError {
            extra: Some(("updatedAt", Value::String(d.updated_at))),
            ..ApiError::new(
                StatusCode::CONFLICT,
                "Someone else saved this design since you opened it. Reload to see their changes.",
            )
        }),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeadBody {
    head_html: String,
}

/// Saves a page's own code for `<head>`; like a site's code it is live at once.
async fn save_head(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<HeadBody>,
) -> ApiResult<Json<Value>> {
    manager(&state, &headers, &org).await?;
    let records = &state.records;
    live(records, &org, "pages", &id, "Page not found").await?;
    if body.head_html.len() > rules::MAX_CODE {
        let message = "This code is too large.".to_owned();
        return Err(ApiError::invalid([("headHtml".to_owned(), message)].into()));
    }
    store::save_head(&records.db, &org, "pages", &id, &body.head_html).await?;
    Ok(Json(json!({ "headHtml": body.head_html })))
}

async fn publish(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let module = design_module(&kind)?;
    Ok(Json(
        publish_design(&state.records, &org, module, &id, &user.email).await?,
    ))
}

/// Puts a design's draft live.
pub async fn publish_design(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    by: &str,
) -> ApiResult<Value> {
    live(records, org, module, id, "Not found").await?;
    let db = &records.db;
    let now = next_stamp(db, org, module, id).await?;
    let d = store::publish(db, org, module, id, by, now.clone()).await?;
    let mut set = Map::new();
    set.insert("status".into(), json!("published"));
    set.insert("publishedVersion".into(), json!(d.published.version));
    set.insert("publishedAt".into(), json!(now));
    let record = merge(records, org, module, id, set, by).await?;
    Ok(json!({ "record": view(&record), "published": d.published, "updatedAt": d.updated_at }))
}

async fn unpublish(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let module = design_module(&kind)?;
    Ok(Json(
        unpublish_design(&state.records, &org, module, &id, &user.email).await?,
    ))
}

/// Takes a design off the live site; its draft stays.
pub async fn unpublish_design(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    by: &str,
) -> ApiResult<Value> {
    live(records, org, module, id, "Not found").await?;
    let now = next_stamp(&records.db, org, module, id).await?;
    store::unpublish(&records.db, org, module, id, by, now).await?;
    let mut set = Map::new();
    set.insert("status".into(), json!("draft"));
    set.insert("publishedAt".into(), Value::Null);
    let record = merge(records, org, module, id, set, by).await?;
    Ok(json!({ "record": view(&record) }))
}

/// One published version, to look at before it is restored: drawn with the site's design of today.
async fn version(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind, id, n)): Path<(String, String, String, i64)>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    let module = design_module(&kind)?;
    live(&state.records, &org, module, &id, "Not found").await?;
    let v = preview::kept_version(&state.records, &org, module, &id, n).await?;
    Ok(Json(json!({
        "version": v.version, "publishedAt": v.published_at, "publishedBy": v.published_by,
        "html": v.draft.html, "css": v.draft.css,
    })))
}

#[derive(Deserialize, Default)]
struct RestoreQuery {
    /// Put it live at once instead of only into the draft.
    #[serde(default)]
    publish: bool,
}

async fn restore_version(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, kind, id, n)): Path<(String, String, String, i64)>,
    Query(q): Query<RestoreQuery>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let module = design_module(&kind)?;
    Ok(Json(
        restore_design(&state.records, &org, module, &id, n, q.publish, &user.email).await?,
    ))
}

/// Brings a published version back into the draft; `publish` makes it live as the next version too.
pub async fn restore_design(
    records: &Records,
    org: &str,
    module: &str,
    id: &str,
    n: i64,
    publish: bool,
    by: &str,
) -> ApiResult<Value> {
    live(records, org, module, id, "Not found").await?;
    let db = &records.db;
    let v = preview::kept_version(records, org, module, id, n).await?;
    let current = store::load_or_new(db, org, module, id).await?;
    let base = (!current.updated_at.is_empty()).then_some(current.updated_at.as_str());
    let now = next_stamp(db, org, module, id).await?;
    let d = match store::save_draft(db, org, module, id, v.draft, base, by, now).await? {
        Saved::Done(d) => d,
        Saved::Stale(_) => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "The design changed while restoring. Try again.",
            ));
        }
    };
    let mut out = json!({ "draft": d.draft, "updatedAt": d.updated_at });
    if publish {
        let live = publish_design(records, org, module, id, by).await?;
        out["published"] = live["published"].clone();
        out["updatedAt"] = live["updatedAt"].clone();
    }
    Ok(out)
}

#[derive(Deserialize)]
struct DuplicateBody {
    title: String,
    path: String,
}

/// A copy of a page at a new address, as a draft, with the original's design.
async fn duplicate_page(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(body): Json<DuplicateBody>,
) -> ApiResult<Response> {
    let (user, _) = member(&state, &headers, &org).await?;
    let made = copy_page(
        &state.records,
        &org,
        &id,
        &body.title,
        &body.path,
        &user.email,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(json!({ "page": view(&made) }))).into_response())
}

/// Makes the copy; a page already at `path` refuses it.
pub async fn copy_page(
    records: &Records,
    org: &str,
    id: &str,
    title: &str,
    path: &str,
    by: &str,
) -> ApiResult<RecordView> {
    let source = live(records, org, "pages", id, "Page not found").await?;
    let mut errors = rules::Errors::new();
    let title = title.trim();
    let path = path.trim().to_lowercase();
    if title.is_empty() {
        errors.insert("title".into(), "Give the page a title".into());
    }
    if !rules::is_site_path(&path) {
        errors.insert(
            "path".into(),
            "A path looks like /about or /safety/tools: lowercase, no trailing slash".into(),
        );
    }
    if !errors.is_empty() {
        return Err(ApiError::invalid(errors));
    }
    let mut values = source.values.clone();
    values.insert("title".into(), json!(title));
    values.insert("path".into(), json!(path));
    values.insert("status".into(), json!("draft"));
    values.insert("publishedVersion".into(), Value::Null);
    values.insert("publishedAt".into(), Value::Null);
    let made = records
        .create(org, "pages", &values, None, &Actor::person(by))
        .await?;
    let now = rules::now_rfc3339();
    store::copy_draft(&records.db, org, "pages", id, &made.id, by, now).await?;
    Ok(made)
}

// ---- Sites ----

/// What each site holds, for the list of sites.
pub async fn overview(records: &Records, org: &str) -> ApiResult<Value> {
    let mut rows: HashMap<String, Value> = HashMap::new();
    for s in records.all(org, "sites", &Map::new()).await? {
        rows.insert(
            s.id,
            json!({ "pages": 0, "published": 0, "components": 0, "entries": 0, "links": 0, "lastPublishedAt": null }),
        );
    }
    for (module, counted) in [
        ("pages", "pages"),
        ("fragments", "components"),
        ("entries", "entries"),
        ("nav-items", "links"),
    ] {
        for r in records.all(org, module, &Map::new()).await? {
            let Some(row) = text(&r.values, "site").and_then(|s| rows.get_mut(&s)) else {
                continue;
            };
            row[counted] = json!(row[counted].as_i64().unwrap_or(0) + 1);
            if module == "pages" && text(&r.values, "status").as_deref() == Some("published") {
                row["published"] = json!(row["published"].as_i64().unwrap_or(0) + 1);
                let at = text(&r.values, "publishedAt");
                if at.as_deref() > row["lastPublishedAt"].as_str() {
                    row["lastPublishedAt"] = json!(at);
                }
            }
        }
    }
    Ok(json!({ "sites": rows }))
}

async fn sites_overview(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(overview(&state.records, &org).await?))
}

/// Where each component of the site is used.
async fn component_uses(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    live(&state.records, &org, "sites", &id, "Site not found").await?;
    let uses = usage::of_site(&state.records, &org, &id).await?;
    Ok(Json(json!({ "uses": uses })))
}

async fn site_design(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (user, access) = member(&state, &headers, &org).await?;
    live(&state.records, &org, "sites", &id, "Site not found").await?;
    let db = &state.records.db;
    let s = store::site_state(db, &org, &id)
        .await
        .map_err(|e| internal(&e))?;
    let revisions = store::revisions(db, &org, &id)
        .await
        .map_err(|e| internal(&e))?;
    Ok(Json(json!({
        "design": s.design,
        "code": s.code,
        "fontsHref": rules::google_fonts_href(&s.design.fonts),
        "css": site_css(&s),
        "revisions": revisions.iter().map(|r| json!({ "revision": r.revision, "section": r.section, "restoredFrom": r.restored_from, "savedBy": r.saved_by, "savedAt": r.saved_at })).collect::<Vec<_>>(),
        "canEdit": can_manage(&user, &access),
    })))
}

async fn save_design(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(design): Json<Design>,
) -> ApiResult<Json<Value>> {
    let user = manager(&state, &headers, &org).await?;
    live(&state.records, &org, "sites", &id, "Site not found").await?;
    rules::check_design(&design).map_err(ApiError::invalid)?;
    let db = &state.records.db;
    let mut s = store::site_state(db, &org, &id)
        .await
        .map_err(|e| internal(&e))?;
    s.design = design;
    let revision = store::save_site(
        db,
        &org,
        &id,
        "design",
        &s,
        None,
        &user.email,
        rules::now_rfc3339(),
    )
    .await
    .map_err(|e| internal(&e))?;
    Ok(Json(json!({ "design": s.design, "revision": revision })))
}

async fn save_code(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
    Json(code): Json<SiteCode>,
) -> ApiResult<Json<Value>> {
    let user = manager(&state, &headers, &org).await?;
    live(&state.records, &org, "sites", &id, "Site not found").await?;
    rules::check_code(&code).map_err(ApiError::invalid)?;
    let db = &state.records.db;
    let mut s = store::site_state(db, &org, &id)
        .await
        .map_err(|e| internal(&e))?;
    s.code = code;
    let revision = store::save_site(
        db,
        &org,
        &id,
        "code",
        &s,
        None,
        &user.email,
        rules::now_rfc3339(),
    )
    .await
    .map_err(|e| internal(&e))?;
    Ok(Json(json!({ "code": s.code, "revision": revision })))
}

/// Brings an earlier design or code back, through the same checks as a save, as a new revision.
async fn restore_revision(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id, n)): Path<(String, String, i64)>,
) -> ApiResult<Json<Value>> {
    let user = manager(&state, &headers, &org).await?;
    live(&state.records, &org, "sites", &id, "Site not found").await?;
    let db = &state.records.db;
    let r = store::revision(db, &org, &id, n)
        .await
        .map_err(|e| internal(&e))?
        .ok_or_else(|| ApiError::not_found("No such revision."))?;
    let mut s = store::site_state(db, &org, &id)
        .await
        .map_err(|e| internal(&e))?;
    let unreadable = || refuse("That revision can no longer be read.");
    if r.section == "design" {
        let design: Design = serde_json::from_str(&r.data).map_err(|_| unreadable())?;
        rules::check_design(&design).map_err(ApiError::invalid)?;
        s.design = design;
    } else {
        let code: SiteCode = serde_json::from_str(&r.data).map_err(|_| unreadable())?;
        rules::check_code(&code).map_err(ApiError::invalid)?;
        s.code = code;
    }
    let revision = store::save_site(
        db,
        &org,
        &id,
        &r.section,
        &s,
        Some(n),
        &user.email,
        rules::now_rfc3339(),
    )
    .await
    .map_err(|e| internal(&e))?;
    Ok(Json(
        json!({ "design": s.design, "code": s.code, "revision": revision }),
    ))
}

/// What the site's settings were before each change, newest first. Bringing one back is an ordinary save.
pub async fn earlier_settings(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let site = live(records, org, "sites", id, "Site not found").await?;
    let list = store::site_settings(&records.db, org, id).await?;
    let items: Vec<Value> = list
        .iter()
        .map(|s| {
            let values: Value = serde_json::from_str(&s.values).unwrap_or_default();
            json!({ "version": s.version, "savedBy": s.saved_by, "savedAt": s.saved_at, "values": values })
        })
        .collect();
    Ok(json!({ "current": view(&site), "items": items }))
}

async fn settings_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(earlier_settings(&state.records, &org, &id).await?))
}

// ---- Navigation ----

#[derive(Deserialize)]
struct Reorder {
    ids: Vec<String>,
}

/// Numbers the links in the order given (0, 1, 2, …); links already in place are left alone.
async fn reorder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(org): Path<String>,
    Json(body): Json<Reorder>,
) -> ApiResult<Json<Value>> {
    let (user, _) = member(&state, &headers, &org).await?;
    let changed = order_links(&state.records, &org, &body.ids, &user.email).await?;
    Ok(Json(json!({ "changed": changed })))
}

pub async fn order_links(
    records: &Records,
    org: &str,
    ids: &[String],
    by: &str,
) -> ApiResult<usize> {
    if ids.len() > 500 {
        return Err(refuse("Reorder at most 500 links at once."));
    }
    let mut changed = 0;
    for (i, id) in ids.iter().enumerate() {
        let current = live(
            records,
            org,
            "nav-items",
            id,
            "A link in the list no longer exists. Reload and try again.",
        )
        .await?;
        #[allow(clippy::cast_precision_loss)]
        let order = i as f64;
        if rules::number(&current.values, "sortOrder") == Some(order) {
            continue;
        }
        let mut set = Map::new();
        set.insert("sortOrder".into(), json!(i));
        merge(records, org, "nav-items", id, set, by).await?;
        changed += 1;
    }
    Ok(changed)
}
