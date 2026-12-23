//! The public API an organization's live site calls (under /api/public/o/<org>, no sign-in): open jobs and
//! their page views, composing a page with its header, footer, components, live blocks and the site's design, and the
//! site's navigation. What is at an address is in `serve.rs`, the forms people fill in in `forms.rs`, the files they
//! attach in `uploads.rs`.
//!
//! These are the engine's public routes (`Extension::public_routes`): no write guard and CORS for any origin, so a
//! visitor's browser on the organization's own site calls them directly. None of them reads the session cookie; each
//! write is rate limited per client address (`X-Real-IP`) and per organization: forms 5 a minute per address and 300 per
//! organization, job views 60 and 6000; past that they answer 429.

use crate::live::{self, Place, Shown};
use crate::routes::{career_settings, internal};
use crate::rules::{self, Part, text};
use crate::store::{self, SiteState};
use crate::{Website, careers, content, domains, forms, preview, seo, serve, uploads};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use mongodb::bson::{Bson, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy::ORGS;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;

/// Public form limits per client address and per organization, per minute (`portal_engine::ratelimit`).
pub const FORM_LIMIT: Limit = Limit::per_minute(5, 300);
/// Job page views are counted more often.
pub const VIEW_LIMIT: Limit = Limit::per_minute(60, 6000);

/// Counts one public write of `scope`; 429 once the address or the organization is over its limit.
pub fn limit(
    state: &AppState,
    headers: &HeaderMap,
    scope: &str,
    org: &str,
    l: Limit,
) -> ApiResult<()> {
    state
        .limiter
        .check(scope, client_ip(headers).as_deref(), org, l)
}

pub fn router(_ext: Arc<Website>) -> Router<AppState> {
    crate::gigs::public_routes()
        .merge(crate::captions::public_routes())
        .merge(crate::banners::public_routes())
        .merge(crate::consent::public_routes())
        .route("/public/o/{org}/jobs", get(jobs))
        .route("/public/o/{org}/jobs/{slug}", get(job))
        .route("/public/o/{org}/jobs/{slug}/view", post(viewed))
        .route("/public/o/{org}/jobs/{slug}/apply", post(forms::apply))
        .route("/public/o/{org}/newsletter", post(forms::subscribe))
        .route(
            "/public/o/{org}/newsletter/unsubscribe",
            post(forms::unsubscribe),
        )
        .route(
            "/public/o/{org}/newsletter/u/{token}",
            get(forms::unsubscribe_page).post(forms::unsubscribe_by_link),
        )
        .route("/public/o/{org}/contact", post(forms::contact))
        .route("/public/o/{org}/challenge", get(forms::challenge))
        .route("/public/o/{org}/files", post(uploads::begin))
        .route("/public/o/{org}/files/{upload}/{part}", post(uploads::part))
        .route("/public/o/{org}/sites/{site}/page", get(serve::page))
        .route("/public/o/{org}/sites/{site}/html", get(serve::html))
        .route("/public/o/{org}/offers", get(content::offers))
        .route("/public/o/{org}/videos", get(content::videos))
        .route("/public/o/{org}/sites/{site}/navigation", get(navigation))
        .route(
            "/public/o/{org}/sites/{site}/sitemap.xml",
            get(seo::sitemap),
        )
        .route("/public/o/{org}/sites/{site}/robots.txt", get(seo::robots))
        .route(
            "/public/o/{org}/sites/{site}/collections/{collection}",
            get(content::entries),
        )
        .route(
            "/public/o/{org}/sites/{site}/collections/{collection}/{slug}",
            get(content::entry),
        )
        .route("/public/domains/{host}", get(domains::known))
        .route("/public/o/{org}/content/{kind}", get(content::list))
        .route("/public/o/{org}/content/{kind}/{slug}", get(content::item))
        .route("/public/o/{org}/preview/{token}", get(preview::show))
}

/// The organization exists here (its `superadmin.org.upserted` arrived) and is not suspended.
pub async fn open_org(records: &Records, org: &str) -> ApiResult<()> {
    let found = records
        .db
        .collection::<mongodb::bson::Document>(ORGS)
        .find_one(doc! { "_id": org, "status": { "$nin": ["suspended", "deleted", "disabled"] } })
        .await
        .map_err(|e| internal(&e))?;
    found
        .map(|_| ())
        .ok_or_else(|| ApiError::not_found("No such organization."))
}

fn sort_jobs(list: &mut [RecordView]) {
    list.sort_by(|a, b| {
        let order = |r: &RecordView| rules::number(&r.values, "sortOrder").unwrap_or(0.0);
        order(a)
            .total_cmp(&order(b))
            .then_with(|| b.created_at.cmp(&a.created_at))
    });
}

async fn published_jobs(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let mut list: Vec<RecordView> = records
        .all(org, "jobs", &Map::new())
        .await?
        .into_iter()
        .filter(|j| rules::flag(&j.values, "published"))
        .collect();
    sort_jobs(&mut list);
    Ok(list)
}

/// The roles the careers page shows: open ones, and closed ones when the settings keep them readable.
pub async fn open_jobs(records: &Records, org: &str) -> ApiResult<Vec<RecordView>> {
    let (settings, _) = career_settings(records, org).await?;
    let now = rules::now_millis();
    let mut list = published_jobs(records, org).await?;
    list.retain(|j| {
        settings.show_closed_jobs || rules::status_of(&j.values, now) == rules::JobStatus::Open
    });
    Ok(list)
}

pub async fn job_by_slug(records: &Records, org: &str, slug: &str) -> ApiResult<RecordView> {
    let slug = slug.trim().to_lowercase();
    published_jobs(records, org)
        .await?
        .into_iter()
        .find(|j| text(&j.values, "slug").as_deref() == Some(slug.as_str()))
        .ok_or_else(|| ApiError::not_found("No such job."))
}

/// Applicant counts per job when the settings show them.
async fn applicants(
    records: &Records,
    org: &str,
    show: bool,
) -> ApiResult<Option<HashMap<String, usize>>> {
    if !show {
        return Ok(None);
    }
    let apps = records.all(org, "applications", &Map::new()).await?;
    Ok(Some(
        rules::application_counts(apps.iter().map(|a| &a.values))
            .into_iter()
            .map(|(k, c)| (k, c.applicants))
            .collect(),
    ))
}

/// Live roles in their order; closed and expired ones only when the settings keep them readable.
async fn jobs(State(state): State<AppState>, Path(org): Path<String>) -> ApiResult<Json<Value>> {
    let records = &state.records;
    open_org(records, &org).await?;
    let (settings, _) = career_settings(records, &org).await?;
    let now = rules::now_millis();
    let counts = applicants(records, &org, settings.show_applicant_count).await?;
    let images = careers::pictures(records, &org).await?;
    let items: Vec<Value> = open_jobs(records, &org)
        .await?
        .iter()
        .map(|j| {
            let count = counts.as_ref().map(|c| c.get(&j.id).copied().unwrap_or(0));
            let mut out = rules::public_job(&j.id, &j.values, &settings, count, now);
            out["imageUrl"] = json!(images.get(&j.id));
            out
        })
        .collect();
    Ok(Json(json!({
        "items": items,
        "contact": { "hrEmail": settings.hr_email, "hrName": settings.hr_name, "hrPhone": settings.hr_phone, "countryCode": settings.country_code },
    })))
}

/// One published role by its address, closed or expired included.
async fn job(
    State(state): State<AppState>,
    Path((org, slug)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let records = &state.records;
    open_org(records, &org).await?;
    let (settings, _) = career_settings(records, &org).await?;
    let j = job_by_slug(records, &org, &slug).await?;
    let counts = applicants(records, &org, settings.show_applicant_count).await?;
    let count = counts.map(|c| c.get(&j.id).copied().unwrap_or(0));
    let mut out = rules::public_job(&j.id, &j.values, &settings, count, rules::now_millis());
    out["imageUrl"] = json!(careers::pictures(records, &org).await?.get(&j.id));
    Ok(Json(out))
}

#[derive(Deserialize, Default)]
struct ViewBody {
    /// The first time in that browser session.
    #[serde(default)]
    first: bool,
}

/// A visitor opened a job page. Counted in place: a view is not an edit, so it makes no version and no event.
async fn viewed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, slug)): Path<(String, String)>,
    body: Option<Json<ViewBody>>,
) -> ApiResult<Json<Value>> {
    limit(&state, &headers, "website-job-view", &org, VIEW_LIMIT)?;
    let records = &state.records;
    open_org(records, &org).await?;
    let j = job_by_slug(records, &org, &slug).await?;
    let first = body.is_some_and(|b| b.first);
    records
        .coll("jobs")
        .update_one(
            doc! { "_id": &j.id, "orgId": &org, "deletedAt": Bson::Null },
            // A pipeline, not `$inc`: a job never viewed may hold null counters, which `$inc` refuses.
            vec![doc! { "$set": {
                "values.viewCount": { "$add": [{ "$ifNull": ["$values.viewCount", 0] }, 1_i32] },
                "values.uniqueViewCount": { "$add": [{ "$ifNull": ["$values.uniqueViewCount", 0] }, i32::from(first)] },
            } }],
        )
        .await
        .map_err(|e| internal(&e))?;
    careers::count_view(records, &org, &j.id, first).await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn site_by_key(records: &Records, org: &str, key: &str) -> ApiResult<RecordView> {
    records
        .all(org, "sites", &Map::new())
        .await?
        .into_iter()
        .find(|s| {
            text(&s.values, "key").as_deref() == Some(key)
                && s.values.get("active").and_then(Value::as_bool) != Some(false)
        })
        .ok_or_else(|| ApiError::not_found("No such site."))
}

/// Which of the site's header and footer a design is drawn with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Chrome {
    pub header: bool,
    pub footer: bool,
}

impl Chrome {
    pub const ALL: Self = Self {
        header: true,
        footer: true,
    };

    /// What a page's settings say; both unless it turns one off.
    pub fn of_page(page: &Map<String, Value>) -> Self {
        let shows = |key: &str| page.get(key).and_then(Value::as_bool) != Some(false);
        Self {
            header: shows("showHeader"),
            footer: shows("showFooter"),
        }
    }
}

/// `body` as visitors get it on `site`: between the site's published header and footer, with its published components
/// in place, its live blocks filled in (`shown` is what a collection's own page shows) and the site's design and code.
/// Also answers that design and code.
pub async fn compose(
    records: &Records,
    org: &str,
    site: Option<&RecordView>,
    body: &Part,
    chrome: Chrome,
    shown: Option<&Shown>,
) -> ApiResult<(Part, SiteState)> {
    let db = &records.db;
    let place = Place {
        records,
        org,
        site,
        shown,
    };
    let Some(site) = site else {
        let s = SiteState::default();
        let out = rules::compose_page(body, None, None, &HashMap::new(), &s.design, &s.code);
        return Ok((fill(&place, out).await?, s));
    };
    let mut of_site = Map::new();
    of_site.insert("site".into(), json!(site.id));
    let fragments = records.all(org, "fragments", &of_site).await?;
    let ids: Vec<String> = fragments.iter().map(|f| f.id.clone()).collect();
    let parts = store::published_parts(db, org, "fragments", &ids).await?;
    let by_key: HashMap<String, Part> = fragments
        .iter()
        .filter_map(|f| Some((text(&f.values, "key")?, parts.get(&f.id)?.clone())))
        .collect();
    let part_of = |field: &str, show: bool| {
        text(&site.values, field)
            .filter(|_| show)
            .and_then(|id| parts.get(&id))
    };
    let s = store::site_state(db, org, &site.id).await?;
    let out = rules::compose_page(
        body,
        part_of("headerFragment", chrome.header),
        part_of("footerFragment", chrome.footer),
        &by_key,
        &s.design,
        &s.code,
    );
    Ok((fill(&place, out).await?, s))
}

/// Fills the live blocks in and adds the designer's own styles, and the script of a form, when the page needs them.
async fn fill(place: &Place<'_>, mut page: Part) -> ApiResult<Part> {
    page.html = live::fill(place, &page.html).await?;
    if page.html.contains("class=\"cms-") {
        page.css = format!("{}\n{}", live::BLOCK_CSS, page.css);
    }
    if page.html.contains("data-cms-form=") {
        page.js = format!("{}\n{}", live::FORM_JS, page.js);
    }
    if page.html.contains("data-cms-captions=") {
        page.js = format!("{}\n{}", crate::captions::SCRIPT, page.js);
    }
    Ok(page)
}

/// The site's active header and footer links, grouped under their headings, in order.
async fn navigation(
    State(state): State<AppState>,
    Path((org, key)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let records = &state.records;
    open_org(records, &org).await?;
    let site = site_by_key(records, &org, &key).await?;
    let mut items: Vec<RecordView> = records
        .all(&org, "nav-items", &Map::new())
        .await?
        .into_iter()
        .filter(|n| {
            text(&n.values, "site").as_deref() == Some(site.id.as_str())
                && n.values.get("active").and_then(Value::as_bool) != Some(false)
        })
        .filter(|n| text(&n.values, "url").is_some_and(|u| rules::is_nav_url(&u)))
        .collect();
    items.sort_by(|a, b| {
        let order = |r: &RecordView| rules::number(&r.values, "sortOrder").unwrap_or(0.0);
        order(a).total_cmp(&order(b))
    });
    let mut out = json!({ "header": [], "footer": [] });
    for area in ["header", "footer"] {
        let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
        for n in items
            .iter()
            .filter(|n| text(&n.values, "area").as_deref() == Some(area))
        {
            let group = text(&n.values, "group").unwrap_or_default();
            let link = json!({ "label": text(&n.values, "label"), "url": text(&n.values, "url"), "newTab": rules::flag(&n.values, "newTab") });
            match groups.iter_mut().find(|(g, _)| *g == group) {
                Some((_, links)) => links.push(link),
                None => groups.push((group, vec![link])),
            }
        }
        out[area] = Value::from(
            groups
                .into_iter()
                .map(|(g, links)| json!({ "group": g, "links": links }))
                .collect::<Vec<_>>(),
        );
    }
    Ok(Json(out))
}
