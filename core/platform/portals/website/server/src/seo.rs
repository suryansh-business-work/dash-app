//! What search engines are told about a site: its sitemap and robots.txt, and for the people who run it which
//! addresses are in the sitemap and which are left out, and why.

use crate::languages::Languages;
use crate::public::{open_org, site_by_key};
use crate::routes::{live, member};
use crate::rules::{self, text};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mail::escape;
use portal_engine::records::{RecordView, Records};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    pub path: String,
    pub title: String,
    /// `page`, or the collection it is in.
    pub kind: &'static str,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeftOut {
    pub path: String,
    pub title: String,
    pub reason: &'static str,
}

/// The site's first domain, where its addresses start.
pub fn origin(site: &RecordView) -> Option<String> {
    site.values
        .get("domains")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .map(rules::clean_domain)
        .filter(|d| !d.is_empty())
        .map(|d| format!("https://{d}"))
}

/// Where job posts live: the careers path of the first active site that publishes them and has a domain.
pub async fn careers_address(records: &Records, org: &str) -> ApiResult<Option<String>> {
    let sites = records.all(org, "sites", &Map::new()).await?;
    Ok(sites
        .iter()
        .filter(|s| s.values.get("active").and_then(Value::as_bool) != Some(false))
        .filter(|s| rules::publishes(&s.values, "careers"))
        .find_map(|s| {
            let path = text(&s.values, "careersPath").unwrap_or_else(|| "/careers".into());
            Some(format!("{}{path}", origin(s)?))
        }))
}

fn join(base: &str, slug: &str) -> String {
    format!("{}/{slug}", base.trim_end_matches('/'))
}

/// Why search engines do not get a page; none when they do.
fn kept_back(v: &Map<String, Value>) -> Option<&'static str> {
    match text(v, "status").as_deref() {
        Some("published") if rules::flag(v, "noindex") => Some("Hidden from search engines"),
        Some("published") if text(v, "canonicalUrl").is_some() => {
            Some("Names another address as the original")
        }
        Some("published") => None,
        Some("archived") => Some("Archived"),
        _ => Some("Not published"),
    }
}

/// Every address of the site: those search engines get, and the pages they do not.
pub async fn addresses(
    records: &Records,
    org: &str,
    site: &RecordView,
) -> ApiResult<(Vec<Address>, Vec<LeftOut>)> {
    let mut of_site = Map::new();
    of_site.insert("site".into(), json!(site.id));
    let mut found: Vec<Address> = Vec::new();
    let mut left_out = Vec::new();
    for p in records.all(org, "pages", &of_site).await? {
        let v = &p.values;
        let path = text(v, "path").unwrap_or_default();
        if text(v, "kind").as_deref().unwrap_or("page") != "page"
            || rules::error_code_of(&path).is_some()
        {
            continue;
        }
        let title = text(v, "title").unwrap_or_default();
        match kept_back(v) {
            Some(reason) => left_out.push(LeftOut {
                path,
                title,
                reason,
            }),
            None => found.push(Address {
                path,
                title,
                kind: "page",
                updated_at: text(v, "publishedAt").unwrap_or(p.updated_at),
            }),
        }
    }
    let mut published = Map::new();
    published.insert("status".into(), json!("published"));
    for (collection, field, default) in rules::COLLECTIONS {
        if !rules::publishes(&site.values, collection) {
            continue;
        }
        let base = text(&site.values, field).unwrap_or_else(|| default.to_owned());
        let mut matching = of_site.clone();
        matching.extend(published.clone());
        matching.insert("collection".into(), json!(collection));
        let mut list = records.all(org, "entries", &matching).await?;
        match collection {
            "blog" => list.extend(records.all(org, "posts", &published).await?),
            "newsroom" => list.extend(records.all(org, "press-releases", &published).await?),
            "products" => list.extend(records.all(org, "products", &published).await?),
            "careers" => {
                let now = rules::now_millis();
                let jobs = records.all(org, "jobs", &Map::new()).await?;
                let open =
                    |j: &RecordView| rules::status_of(&j.values, now) == rules::JobStatus::Open;
                list.extend(jobs.into_iter().filter(open));
            }
            _ => {}
        }
        for r in list {
            let v = &r.values;
            if rules::flag(v, "noindex") || text(v, "canonicalUrl").is_some() {
                continue;
            }
            found.push(Address {
                path: join(&base, &text(v, "slug").unwrap_or_default()),
                title: text(v, "title").unwrap_or_default(),
                kind: collection,
                updated_at: r.updated_at,
            });
        }
    }
    let mut seen = HashSet::new();
    found.retain(|a| seen.insert(a.path.clone()));
    found.sort_by(|a, b| a.path.cmp(&b.path));
    left_out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((found, left_out))
}

fn sitemap_xml(origin: &str, addresses: &[Address], l: &Languages) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" xmlns:xhtml=\"http://www.w3.org/1999/xhtml\">\n",
    );
    for a in addresses {
        let versions = l.versions(&a.path);
        // Every version names all of them, itself included.
        let mut others = String::new();
        for (language, path) in versions.iter().filter(|_| versions.len() > 1) {
            let _ = write!(
                others,
                "<xhtml:link rel=\"alternate\" hreflang=\"{language}\" href=\"{}\"/>",
                escape(&format!("{origin}{path}"))
            );
        }
        for (_, path) in &versions {
            let _ = writeln!(
                out,
                "<url><loc>{}</loc><lastmod>{}</lastmod>{others}</url>",
                escape(&format!("{origin}{path}")),
                escape(&a.updated_at)
            );
        }
    }
    out.push_str("</urlset>\n");
    out
}

fn robots_txt(site: &RecordView) -> String {
    if rules::flag(&site.values, "hideFromSearch") {
        return "User-agent: *\nDisallow: /\n".into();
    }
    let mut out = String::from("User-agent: *\nAllow: /\n");
    for path in site
        .values
        .get("blockedPaths")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let _ = writeln!(out, "Disallow: {path}");
    }
    if let Some(o) = origin(site) {
        let _ = write!(out, "\nSitemap: {o}/sitemap.xml\n");
    }
    out
}

fn plain(mime: &'static str, body: String) -> Response {
    let mime = [(header::CONTENT_TYPE, HeaderValue::from_static(mime))];
    (mime, body).into_response()
}

/// `GET sites/{site}/sitemap.xml`: for the live site to answer at its own `/sitemap.xml`.
pub async fn sitemap(
    State(state): State<AppState>,
    Path((org, key)): Path<(String, String)>,
) -> ApiResult<Response> {
    sitemap_of(&state.records, &org, &key).await
}

pub async fn sitemap_of(records: &Records, org: &str, key: &str) -> ApiResult<Response> {
    open_org(records, org).await?;
    let site = site_by_key(records, org, key).await?;
    let origin = origin(&site).ok_or_else(|| {
        ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Add a domain to the site first: a sitemap lists full addresses.",
        )
    })?;
    let list = if rules::flag(&site.values, "hideFromSearch") {
        Vec::new()
    } else {
        addresses(records, org, &site).await?.0
    };
    Ok(plain(
        "application/xml; charset=utf-8",
        sitemap_xml(&origin, &list, &Languages::of(&site.values)),
    ))
}

/// `GET sites/{site}/robots.txt`, the same way.
pub async fn robots(
    State(state): State<AppState>,
    Path((org, key)): Path<(String, String)>,
) -> ApiResult<Response> {
    robots_of(&state.records, &org, &key).await
}

pub async fn robots_of(records: &Records, org: &str, key: &str) -> ApiResult<Response> {
    open_org(records, org).await?;
    let site = site_by_key(records, org, key).await?;
    Ok(plain("text/plain; charset=utf-8", robots_txt(&site)))
}

/// What the "Search engines" tab and the MCP tool show.
pub async fn overview(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let site = live(records, org, "sites", id, "Site not found").await?;
    let (found, left_out) = addresses(records, org, &site).await?;
    let key = text(&site.values, "key").unwrap_or_default();
    let base = portal_url("website");
    let at = |file: &str| format!("{base}/api/public/o/{org}/sites/{key}/{file}");
    Ok(json!({
        "origin": origin(&site),
        "hidden": rules::flag(&site.values, "hideFromSearch"),
        "sitemapUrl": at("sitemap.xml"),
        "robotsUrl": at("robots.txt"),
        "robots": robots_txt(&site),
        "addresses": found,
        "leftOut": left_out,
    }))
}

pub async fn search_engines(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((org, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    member(&state, &headers, &org).await?;
    Ok(Json(overview(&state.records, &org, &id).await?))
}
