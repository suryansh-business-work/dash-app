//! What a visitor gets at an address of a site: a page somebody designed, the list of a collection, one of its items, or
//! the site's 404 page. It answers as parts for a site that builds its own document (`…/page`) and as a whole HTML
//! document (`…/html`).

use crate::items::{self, Shelf};
use crate::languages::{self, Languages};
use crate::live::{self, Shown};
use crate::preview::{self, Document};
use crate::public::{Chrome, compose, open_org, site_by_key};
use crate::rules::{self, Part, text};
use crate::store;
use crate::{banners, consent};
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mail::escape;
use portal_engine::records::{RecordView, Records};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::fmt::Write as _;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Address {
    pub path: String,
    /// Which page of a collection's list, from 1.
    pub page: usize,
    /// Only the items of one category.
    pub category: String,
}

/// An address, drawn.
pub struct Served {
    pub status: u16,
    /// `page`, `list` or `item`.
    pub kind: &'static str,
    pub title: String,
    pub seo: Value,
    pub part: Part,
    pub head_html: String,
    pub body_end_html: String,
    pub fonts_href: Option<String>,
    pub font_urls: Vec<String>,
    /// The language the page is in, like `de-AT`.
    pub language: String,
    /// The same page in every language: the language and its whole address.
    pub alternates: Vec<(String, String)>,
}

impl Served {
    pub fn json(&self) -> Value {
        json!({
            "status": self.status,
            "kind": self.kind,
            "title": self.title,
            "seo": self.seo,
            "html": self.part.html,
            "css": self.part.css,
            "js": self.part.js,
            "headHtml": self.head_html,
            "bodyEndHtml": self.body_end_html,
            "fontsHref": self.fonts_href,
            "fontUrls": self.font_urls,
            "language": self.language,
            "alternates": self.alternates.iter().map(|(l, url)| json!({ "language": l, "url": url })).collect::<Vec<_>>(),
        })
    }
}

/// What is at the address, before it is drawn.
struct Found<'a> {
    page: Option<&'a RecordView>,
    /// The collection's standard page while it has no template of its own.
    standard: Option<String>,
    shown: Option<Shown>,
    status: u16,
}

fn is_kind(p: &RecordView, kind: &str) -> bool {
    text(&p.values, "kind").as_deref().unwrap_or("page") == kind
}

/// A list or an item of one of the site's collections.
async fn collection<'a>(
    records: &Records,
    org: &str,
    site: &RecordView,
    pages: &'a [RecordView],
    a: &Address,
    path: &str,
) -> ApiResult<Option<Found<'a>>> {
    for (name, _, _) in rules::COLLECTIONS {
        let Some(base) = items::base_of(&site.values, name) else {
            continue;
        };
        let slug = path.strip_prefix(&format!("{base}/"));
        if path != base && slug.is_none_or(|s| s.contains('/')) {
            continue;
        }
        let shelf = Shelf::open(records, org, Some(site), name).await?;
        let (kind, shown) = match slug {
            Some(slug) => {
                let Some(item) = shelf.one(records, org, Some(slug)) else {
                    return Ok(None);
                };
                let shown = Shown::Item {
                    collection: name.into(),
                    path: Some(base),
                    item,
                };
                ("collection-detail", shown)
            }
            None => {
                let category = a.category.trim().to_owned();
                let mut items = shelf.all(records, org);
                items.retain(|i| category.is_empty() || i["category"].as_str() == Some(&category));
                let shown = Shown::List {
                    collection: name.into(),
                    path: base,
                    items,
                    page: a.page.max(1),
                    category,
                };
                ("collection-list", shown)
            }
        };
        let page = pages
            .iter()
            .find(|p| is_kind(p, kind) && text(&p.values, "collection").as_deref() == Some(name));
        return Ok(Some(Found {
            standard: page.is_none().then(|| live::standard(kind, name)),
            page,
            shown: Some(shown),
            status: 200,
        }));
    }
    Ok(None)
}

/// The title, description and card of a page: its own words, then the item's, then the site's.
async fn seo(
    records: &Records,
    org: &str,
    site: &RecordView,
    found: &Found<'_>,
) -> ApiResult<(String, Value)> {
    let none = Map::new();
    let v = found.page.map_or(&none, |p| &p.values);
    let s = &site.values;
    let item = match &found.shown {
        Some(Shown::Item { item, .. }) => item,
        _ => &Value::Null,
    };
    let of_item = |key: &str| item["seo"][key].as_str().map(str::to_owned);
    // The template's own title would be the same for every item.
    let own = |key: &str| text(v, key).filter(|_| item.is_null());
    let pick = |key: &str, site_key: &str| own(key).or_else(|| text(s, site_key));
    let title = match &found.shown {
        Some(Shown::Item { item, .. }) => item["title"].as_str().unwrap_or_default().to_owned(),
        Some(Shown::List { collection, .. }) => {
            own("seoTitle").unwrap_or_else(|| live::collection_title(collection).to_owned())
        }
        None => text(v, "title").unwrap_or_default(),
    };
    let named = match &found.shown {
        Some(_) => Some(of_item("title").unwrap_or_else(|| title.clone())),
        None => pick("seoTitle", "seoTitle"),
    };
    let json_ld = if item.is_null() {
        pick("jsonLd", "jsonLd").filter(|j| rules::is_json_or_blank(j))
    } else {
        Some(items::structured(records, org, item).await?)
    };
    let noindex = rules::flag(v, "noindex")
        || rules::flag(s, "hideFromSearch")
        || item["seo"]["noindex"] == true
        || found.status != 200;
    let out = json!({
        "title": named,
        "description": of_item("description").or_else(|| pick("metaDescription", "seoDescription")),
        "image": of_item("image").or_else(|| pick("ogImageUrl", "ogImageUrl")),
        "canonical": of_item("canonical").or_else(|| own("canonicalUrl")),
        "noindex": noindex,
        "ogTitle": of_item("title").or_else(|| pick("ogTitle", "ogTitle")),
        "ogDescription": of_item("description").or_else(|| pick("ogDescription", "ogDescription")),
        "twitterCard": text(s, "twitterCard").unwrap_or_else(|| "summary".into()),
        "keywords": pick("keywords", "keywords"),
        "jsonLd": json_ld,
        "favicon": text(s, "faviconUrl"),
    });
    Ok((title, out))
}

/// Draws the address `a` of the site `key`, in the language the address names.
pub async fn at(records: &Records, org: &str, key: &str, a: &Address) -> ApiResult<Served> {
    let site = site_by_key(records, org, key).await?;
    let l = Languages::of(&site.values);
    let path = a.path.trim().to_lowercase();
    let (market, rest) = l.split(&path);
    let bare = Address {
        path: rest.to_owned(),
        page: a.page,
        category: a.category.clone(),
    };
    let mut s = drawn(records, org, &site, &bare).await?;
    languages::dress(records, org, &site, &l, (market, rest), &mut s).await?;
    Ok(s)
}

/// Draws the address `a` as it was written.
pub async fn drawn(
    records: &Records,
    org: &str,
    site: &RecordView,
    a: &Address,
) -> ApiResult<Served> {
    let mut live_pages = Map::new();
    live_pages.insert("site".into(), json!(site.id));
    live_pages.insert("status".into(), json!("published"));
    let pages = records.all(org, "pages", &live_pages).await?;
    let path = a.path.trim().to_lowercase();
    let page_at = |want: &str| {
        pages
            .iter()
            .find(|p| is_kind(p, "page") && text(&p.values, "path").as_deref() == Some(want))
    };
    let mut found = match page_at(&path) {
        Some(p) => Some(Found {
            page: Some(p),
            standard: None,
            shown: None,
            status: rules::error_code_of(&path).unwrap_or(200),
        }),
        None => collection(records, org, site, &pages, a, &path).await?,
    };
    if found.is_none() {
        found = page_at("/404").map(|p| Found {
            page: Some(p),
            standard: None,
            shown: None,
            status: 404,
        });
    }
    let found = found.ok_or_else(|| ApiError::not_found("No such page."))?;
    let (mut body, head, chrome) = match found.page {
        Some(p) => {
            let d = store::load_or_new(&records.db, org, "pages", &p.id).await?;
            (d.published.part(), d.head_html, Chrome::of_page(&p.values))
        }
        None => (
            Part {
                html: found.standard.clone().unwrap_or_default(),
                ..Part::default()
            },
            String::new(),
            Chrome::ALL,
        ),
    };
    // The banners of this address, and the box that asks what visitors allow.
    let placed = banners::placed(records, org, site, &path).await?;
    body.html = placed.around(&body.html);
    let (mut part, s) = compose(
        records,
        org,
        Some(site),
        &body,
        chrome,
        found.shown.as_ref(),
    )
    .await?;
    if !placed.is_empty() {
        part.html = format!("{}{}", placed.strips, part.html);
        part.css = format!("{}\n{}", banners::CSS, part.css);
        part.js = format!("{}\n{}", banners::JS, part.js);
    }
    consent::add(&mut part, org, site);
    let (title, seo) = seo(records, org, site, &found).await?;
    Ok(Served {
        status: found.status,
        kind: match &found.shown {
            Some(Shown::List { .. }) => "list",
            Some(Shown::Item { .. }) => "item",
            None => "page",
        },
        title,
        seo,
        part,
        head_html: format!("{}{head}", s.code.head_html),
        body_end_html: s.code.body_end_html,
        fonts_href: rules::google_fonts_href(&s.design.fonts),
        font_urls: s.design.font_urls,
        language: String::new(),
        alternates: Vec::new(),
    })
}

/// `GET sites/{site}/page?path=`: the parts of the page, as JSON. An address with nothing on it answers the site's
/// /404 page (when it has one) with `status: 404`.
pub async fn page(
    State(state): State<AppState>,
    Path((org, key)): Path<(String, String)>,
    Query(a): Query<Address>,
) -> ApiResult<Json<Value>> {
    let records = &state.records;
    open_org(records, &org).await?;
    Ok(Json(at(records, &org, &key, &a).await?.json()))
}

/// What goes into the document's head for search engines and shared links.
fn head_of(seo: &Value) -> String {
    let mut out = String::new();
    let mut meta = |attribute: &str, name: &str, value: Option<&str>| {
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            let value = escape(value);
            let _ = write!(out, "<meta {attribute}=\"{name}\" content=\"{value}\">");
        }
    };
    let of = |key: &str| seo[key].as_str();
    meta("name", "description", of("description"));
    meta("name", "keywords", of("keywords"));
    meta(
        "name",
        "robots",
        (seo["noindex"] == true).then_some("noindex"),
    );
    meta("property", "og:title", of("ogTitle").or(of("title")));
    meta(
        "property",
        "og:description",
        of("ogDescription").or(of("description")),
    );
    meta("property", "og:image", of("image"));
    let card = match of("twitterCard") {
        Some("summary-large-image") => "summary_large_image",
        _ => "summary",
    };
    meta("name", "twitter:card", Some(card));
    for (rel, key) in [("canonical", "canonical"), ("icon", "favicon")] {
        if let Some(to) = of(key).filter(|v| !v.is_empty()) {
            let _ = write!(out, "<link rel=\"{rel}\" href=\"{}\">", escape(to));
        }
    }
    if let Some(data) = of("jsonLd").filter(|v| !v.trim().is_empty()) {
        // Text inside a script ends at its closing tag; `\/` is the same slash in JSON.
        let data = data.replace("</", "<\\/");
        let _ = write!(out, "<script type=\"application/ld+json\">{data}</script>");
    }
    out
}

/// `GET sites/{site}/html?path=`: the whole document, for a web server that only passes pages on. On this address it
/// runs in a sandbox (`preview::CSP`), away from the portal; the site's own web server sets its own rules.
pub async fn html(
    State(state): State<AppState>,
    Path((org, key)): Path<(String, String)>,
    Query(a): Query<Address>,
) -> ApiResult<Response> {
    let mut res = document(&state.records, &org, &key, &a, preview::CSP).await?;
    res.headers_mut().insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex"),
    );
    Ok(res)
}

/// On the organization's own domain a page runs its own scripts, so only what no site needs is shut.
pub const SITE_CSP: &str = "object-src 'none'; base-uri 'self'; frame-ancestors 'self'";

/// The whole document of an address, under the rules `csp`.
pub async fn document(
    records: &Records,
    org: &str,
    key: &str,
    a: &Address,
    csp: &'static str,
) -> ApiResult<Response> {
    open_org(records, org).await?;
    let s = at(records, org, key, a).await?;
    let mut stylesheets: Vec<String> = s.fonts_href.into_iter().collect();
    stylesheets.extend(s.font_urls);
    let mut head = head_of(&s.seo);
    for (language, url) in &s.alternates {
        let _ = write!(
            head,
            "<link rel=\"alternate\" hreflang=\"{language}\" href=\"{}\">",
            escape(url)
        );
    }
    let title = s.seo["title"].as_str().unwrap_or(&s.title).to_owned();
    let page = preview::document(&Document {
        title,
        note: None,
        part: s.part,
        head: format!("{head}{}", s.head_html),
        body_end: s.body_end_html,
        stylesheets,
        language: s.language,
    });
    let status = StatusCode::from_u16(s.status).unwrap_or(StatusCode::OK);
    let mut res = (status, Html(page)).into_response();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, csp),
        (header::CACHE_CONTROL, "public, max-age=60"),
    ] {
        res.headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    Ok(res)
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn the_head_says_what_search_engines_and_cards_need() {
        let head = head_of(&json!({
            "title": "A & B", "description": "Say \"hi\"", "image": "https://a.co/x.png", "canonical": "https://a.co/", "noindex": true,
            "twitterCard": "summary-large-image", "jsonLd": "{\"a\":\"</script>\"}", "favicon": null, "keywords": "",
        }));
        for part in [
            "<meta property=\"og:title\" content=\"A &amp; B\">",
            "<meta name=\"description\" content=\"Say &quot;hi&quot;\">",
            "<meta name=\"robots\" content=\"noindex\">",
            "summary_large_image",
            "<link rel=\"canonical\" href=\"https://a.co/\">",
            "{\"a\":\"<\\/script>\"}",
        ] {
            assert!(head.contains(part), "{part}: {head}");
        }
        assert!(!head.contains("keywords") && !head.contains("rel=\"icon\""));
    }
}
