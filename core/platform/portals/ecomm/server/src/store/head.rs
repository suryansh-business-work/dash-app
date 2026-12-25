//! What search engines and messengers read of the shop page: its title, description, share image and the facts of a
//! product as schema.org has them, in the page itself before any script runs; the sitemap and robots.txt. The page is
//! the portal's own `index.html`, which then works as before.

use super::{READS, active, catalogue, opened, picture, shown_collections};
use crate::money;
use crate::notices::{page_url, shop_name};
use crate::products::{self, Detail};
use crate::settings::Settings;
use crate::tx::Stored;
use crate::util::{Values, opt, s, yes};
use axum::Router;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use futures::TryStreamExt;
use mongodb::bson::{Document, doc};
use portal_engine::config::portal_url;
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::http::AppState;
use portal_engine::mail::escape;
use portal_engine::records::{RecordView, Records};
use portal_engine::tenancy;
use serde::Deserialize;
use serde_json::{Value, json};
use std::fmt::Write;

const SCHEMA: &str = "https://schema.org";
/// A sitemap may hold 50,000 addresses.
const MOST: i64 = 45_000;
/// What a portal without its built page (a test) is dressed on.
const SHELL: &str = "<!doctype html><html lang=\"en\"><head><title></title></head><body><div id=\"root\"></div></body></html>";
/// Only the shop pages are for everybody; their scripts read the shop's public answers.
const ROBOTS: &str = "User-agent: *\nDisallow: /o/\nDisallow: /api/\nAllow: /api/public/shop/\n";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/robots.txt", get(|| async { ROBOTS }))
        .route("/p/{org}", get(front))
        .route("/p/{org}/", get(front))
        .route("/p/{org}/sitemap.xml", get(sitemap))
        .route("/p/{org}/app.webmanifest", get(manifest))
        .route("/p/{org}/{*path}", get(page))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Asked {
    category: String,
    collection: String,
    brand: String,
    q: String,
}

/// What one page says of itself.
#[derive(Debug, Default)]
struct Head {
    /// Empty for the first page.
    title: String,
    text: String,
    image: Option<String>,
    /// Its one address, after `/p/{org}`.
    at: String,
    /// Not for search engines: carts, accounts, searches.
    hidden: bool,
    product: bool,
    /// Its picture is worth showing large.
    large: bool,
    data: Vec<Value>,
}

fn image_url(org: &str, id: &str) -> String {
    format!("{}/api/public/shop/{org}/images/{id}", portal_url("ecomm"))
}

fn crumbs(path: &[(String, String)]) -> Value {
    let items = path.iter().enumerate().map(
        |(i, (name, url))| json!({ "@type": "ListItem", "position": i + 1, "name": name, "item": url }),
    );
    json!({ "@context": SCHEMA, "@type": "BreadcrumbList", "itemListElement": items.collect::<Vec<_>>() })
}

/// A short text for under a result: the first that says something.
fn summary(v: &Values, keys: &[&str]) -> String {
    let found = keys.iter().map(|k| s(v, k).trim()).find(|t| !t.is_empty());
    let plain = found
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if plain.chars().count() <= 160 {
        return plain;
    }
    let cut: String = plain.chars().take(157).collect();
    format!("{}...", cut.rsplit_once(' ').map_or(cut.as_str(), |c| c.0))
}

/// A product as schema.org has it: its price, whether it is there and its stars; where it stands in the shop; and its
/// questions. `path`: its categories from the top, by address and name.
pub fn structured(
    org: &str,
    currency: &str,
    p: &Stored,
    d: &Detail,
    brand: Option<&str>,
    path: &[(String, String)],
) -> Vec<Value> {
    let v = p.values();
    let url = page_url(org, &format!("/item/{}", s(v, "slug")));
    let on: Vec<_> = d.variants.iter().filter(|x| x.active).collect();
    let there = |x: &&&products::Variant| {
        !x.expired() && (!yes(v, "trackStock") || x.stock >= x.per_order(i64::MAX).0.max(1))
    };
    let stock = if on.iter().any(|x| there(&x)) {
        "InStock"
    } else if yes(v, "allowBackorder") {
        "BackOrder"
    } else {
        "OutOfStock"
    };
    let prices = || on.iter().map(|x| x.price);
    let (low, high) = (prices().min().unwrap_or(0), prices().max().unwrap_or(0));
    let mut offer = json!({ "url": url, "priceCurrency": currency, "availability": format!("{SCHEMA}/{stock}") });
    if low == high {
        offer["@type"] = json!("Offer");
        offer["price"] = money::major(low);
    } else {
        offer["@type"] = json!("AggregateOffer");
        offer["lowPrice"] = money::major(low);
        offer["highPrice"] = money::major(high);
        offer["offerCount"] = json!(on.len());
    }
    let images: Vec<String> = v["images"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|i| i["id"].as_str())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
        .iter()
        .map(|id| image_url(org, id))
        .collect();
    let mut product = json!({
        "@context": SCHEMA, "@type": "Product", "name": v["name"], "url": url, "image": images,
        "description": summary(v, &["shortDescription", "description", "name"]), "offers": offer,
        "sku": on.first().map_or("", |x| x.sku.as_str()),
    });
    if let Some(b) = brand {
        product["brand"] = json!({ "@type": "Brand", "name": b });
    }
    let reviews = crate::util::int(v, "reviewCount");
    if reviews > 0 {
        product["aggregateRating"] = json!({ "@type": "AggregateRating", "ratingValue": v["rating"], "reviewCount": reviews });
    }
    let mut way = vec![("All products".to_owned(), page_url(org, "/shop"))];
    way.extend(path.iter().map(|(slug, name)| {
        let at = format!("/shop?category={slug}");
        (name.clone(), page_url(org, &at))
    }));
    way.push((s(v, "name").to_owned(), url));
    let mut out = vec![product, crumbs(&way)];
    if !d.content.questions.is_empty() {
        let asked = d.content.questions.iter().map(|q| {
            json!({ "@type": "Question", "name": q.name, "acceptedAnswer": { "@type": "Answer", "text": q.value } })
        });
        out.push(json!({ "@context": SCHEMA, "@type": "FAQPage", "mainEntity": asked.collect::<Vec<_>>() }));
    }
    out
}

/// The categories a product is in, from the top, by address and name.
pub fn way_to(categories: &[RecordView], v: &Values) -> Vec<(String, String)> {
    let mut path = Vec::new();
    let mut at = opt(v, "category");
    while let Some(c) = at.and_then(|id| categories.iter().find(|c| c.id == id)) {
        let of = |k| s(&c.values, k).to_owned();
        path.insert(0, (of("slug"), of("name")));
        at = opt(&c.values, "parent").filter(|_| path.len() < 5);
    }
    path
}

async fn logo(records: &Records, org: &str) -> ApiResult<Option<String>> {
    let has = tenancy::logo(&records.db, org).await?.is_some();
    Ok(has.then(|| format!("{}/api/public/shop/{org}/logo", portal_url("ecomm"))))
}

/// The list of a category, a collection or one brand.
async fn list(records: &Records, org: &str, q: &Asked) -> ApiResult<Head> {
    let (key, slug, all) = if !q.category.is_empty() {
        let all = active(records, org, "categories").await?;
        ("category", &q.category, all)
    } else if !q.collection.is_empty() {
        let all = shown_collections(records, org).await?;
        ("collection", &q.collection, all)
    } else if !q.brand.is_empty() && !q.brand.contains(',') {
        ("brand", &q.brand, active(records, org, "brands").await?)
    } else {
        return Ok(Head {
            title: "All products".into(),
            at: "/shop".into(),
            hidden: !q.q.is_empty(),
            ..Head::default()
        });
    };
    let r = all
        .iter()
        .find(|r| s(&r.values, "slug") == slug)
        .ok_or_else(|| ApiError::not_found("There is no such list."))?;
    let v = &r.values;
    let photo = if key == "brand" { "logo" } else { "image" };
    Ok(Head {
        title: summary(v, &["seoTitle", "name"]),
        text: summary(v, &["seoDescription", "description"]),
        image: picture(v, photo).as_str().map(|id| image_url(org, id)),
        at: format!("/shop?{key}={slug}"),
        hidden: !q.q.is_empty(),
        ..Head::default()
    })
}

async fn item(records: &Records, org: &str, slug: &str) -> ApiResult<Head> {
    let p = catalogue::by_slug(records, org, slug).await?;
    let v = p.values();
    let brands = active(records, org, "brands").await?;
    let brand = opt(v, "brand").and_then(|b| brands.iter().find(|r| r.id == b));
    let way = way_to(&active(records, org, "categories").await?, v);
    let brand = brand.map(|b| s(&b.values, "name"));
    let currency = records.currency(org);
    Ok(Head {
        title: summary(v, &["seoTitle", "name"]),
        text: summary(v, &["seoDescription", "shortDescription", "description"]),
        image: v["images"][0]["id"].as_str().map(|id| image_url(org, id)),
        at: format!("/item/{slug}"),
        hidden: false,
        product: true,
        large: false,
        data: structured(org, &currency, &p, &p.detail()?, brand, &way),
    })
}

async fn head(
    records: &Records,
    org: &str,
    settings: &Settings,
    name: &str,
    path: &str,
    q: &Asked,
) -> ApiResult<Head> {
    let plain = |title: &str| Head {
        title: title.into(),
        at: format!("/{path}"),
        ..Head::default()
    };
    Ok(match path.split('/').collect::<Vec<_>>()[..] {
        [""] => {
            let url = page_url(org, "");
            let find = format!("{url}/shop?q={{search_term_string}}");
            let mut shop = json!({ "@context": SCHEMA, "@type": "OnlineStore", "name": name, "url": url, "sameAs": settings.page.social_links });
            if let Some(logo) = logo(records, org).await? {
                shop["logo"] = json!(logo);
            }
            let site = json!({
                "@context": SCHEMA, "@type": "WebSite", "name": name, "url": url,
                "potentialAction": { "@type": "SearchAction", "target": { "@type": "EntryPoint", "urlTemplate": find }, "query-input": "required name=search_term_string" },
            });
            Head {
                data: vec![shop, site],
                ..Head::default()
            }
        }
        ["shop"] => list(records, org, q).await?,
        ["deals"] => plain("Deals"),
        ["gift-cards"] if settings.gifts.on => plain("Gift cards"),
        ["item", slug] => item(records, org, slug).await?,
        ["sellers", slug] => {
            let v = super::sellers::by_slug(records, org, slug).await?;
            let logo = Some(v.profile.logo.clone()).filter(|l| !l.is_empty());
            let about = json!({ "about": v.profile.about });
            let text = about
                .as_object()
                .map(|a| summary(a, &["about"]))
                .unwrap_or_default();
            Head {
                title: v.name.clone(),
                text,
                image: logo,
                at: format!("/sellers/{slug}"),
                ..Head::default()
            }
        }
        ["pages", slug] => {
            let all = active(records, org, "pages").await?;
            let p = all.iter().find(|p| s(&p.values, "slug") == slug);
            let p = p.ok_or_else(|| ApiError::not_found("There is no such page."))?;
            Head {
                text: summary(&p.values, &["content"]),
                ..plain(s(&p.values, "title"))
            }
        }
        _ => Head {
            hidden: true,
            ..Head::default()
        },
    })
}

/// The tags of a page; `home`: the title the shop chose for its first one. Everything in them was typed by somebody, so everything is escaped.
fn tags(org: &str, name: &str, home: &str, h: &Head) -> String {
    let title = if h.title.is_empty() {
        if home.is_empty() { name } else { home }.to_owned()
    } else {
        format!("{} | {name}", h.title)
    };
    let url = page_url(org, &h.at);
    let mut out = format!("<title>{}</title>", escape(&title));
    let mut meta = |key: &str, name: &str, value: &str| {
        if !value.is_empty() {
            let _ = write!(
                out,
                "<meta {key}=\"{name}\" content=\"{}\" />",
                escape(value)
            );
        }
    };
    meta("name", "description", &h.text);
    meta("name", "robots", if h.hidden { "noindex" } else { "" });
    meta(
        "property",
        "og:type",
        if h.product { "product" } else { "website" },
    );
    meta("property", "og:site_name", name);
    meta("property", "og:title", &title);
    meta("property", "og:description", &h.text);
    meta("property", "og:url", &url);
    let image = h.image.as_deref().unwrap_or_default();
    meta("property", "og:image", image);
    let card = if h.large {
        "summary_large_image"
    } else {
        "summary"
    };
    meta("name", "twitter:card", card);
    let app = format!("/p/{org}/app.webmanifest");
    let _ = write!(out, "<link rel=\"manifest\" href=\"{app}\" />");
    if !h.hidden {
        let _ = write!(out, "<link rel=\"canonical\" href=\"{}\" />", escape(&url));
    }
    for data in &h.data {
        // `<` could close the tag.
        let text = data.to_string().replace('<', "\\u003c");
        let _ = write!(out, "<script type=\"application/ld+json\">{text}</script>");
    }
    out
}

/// `shell` without what stands between `from` and `to`.
fn without(shell: &str, from: &str, to: &str) -> String {
    let cut = shell
        .split_once(from)
        .and_then(|(before, rest)| rest.split_once(to).map(|(_, after)| (before, after)));
    cut.map_or_else(|| shell.to_owned(), |(b, a)| format!("{b}{a}"))
}

fn dressed(shell: &str, tags: &str) -> String {
    let shell = without(shell, "<title>", "</title>");
    let shell = without(&shell, "<meta name=\"description\"", ">");
    shell.replacen("</head>", &format!("{tags}</head>"), 1)
}

async fn told(st: &AppState, h: &HeaderMap, org: &str, path: &str, q: &Asked) -> ApiResult<String> {
    let settings = opened(st, h, org, READS).await?;
    let records = &st.records;
    let name = shop_name(records, org, &settings).await?;
    let mut head = head(records, org, &settings, &name, path, q).await?;
    if head.text.is_empty() {
        let page = &settings.page;
        let own = Some(&page.seo_description).filter(|t| !t.is_empty());
        head.text.clone_from(own.unwrap_or(&page.tagline));
    }
    head.large = head.product && head.image.is_some();
    if head.image.is_none() {
        let own = &settings.page.share_picture;
        head.large = !own.is_empty();
        head.image = if own.is_empty() {
            logo(records, org).await?
        } else {
            Some(image_url(org, own))
        };
    }
    // Nobody should find a shop that is only being tried out.
    head.hidden = head.hidden || settings.page.test;
    Ok(tags(org, &name, &settings.page.seo_title, &head))
}

/// The page with what it says of itself. What is not there answers 404 and still opens, to say so.
async fn served(st: &AppState, h: &HeaderMap, org: &str, path: &str, q: &Asked) -> Response {
    let file = st.cfg.static_dir.join("index.html");
    let shell = std::fs::read_to_string(file).unwrap_or_else(|_| SHELL.to_owned());
    let fresh = [(header::CACHE_CONTROL, "no-cache")];
    match told(st, h, org, path, q).await {
        Ok(tags) => (fresh, Html(dressed(&shell, &tags))).into_response(),
        Err(e) if e.status == StatusCode::NOT_FOUND => {
            (e.status, fresh, Html(shell)).into_response()
        }
        Err(_) => (fresh, Html(shell)).into_response(),
    }
}

async fn front(State(st): State<AppState>, Path(org): Path<String>, h: HeaderMap) -> Response {
    served(&st, &h, &org, "", &Asked::default()).await
}

async fn page(
    State(st): State<AppState>,
    Path((org, path)): Path<(String, String)>,
    q: Result<Query<Asked>, QueryRejection>,
    h: HeaderMap,
) -> Response {
    let q = q.map(|q| q.0).unwrap_or_default();
    served(&st, &h, &org, path.trim_end_matches('/'), &q).await
}

fn entry(out: &mut String, url: &str, changed: &str, images: &[String]) {
    let _ = write!(out, "<url><loc>{}</loc>", escape(url));
    if let Some(day) = changed.get(..10) {
        let _ = write!(out, "<lastmod>{day}</lastmod>");
    }
    for i in images {
        let _ = write!(
            out,
            "<image:image><image:loc>{}</image:loc></image:image>",
            escape(i)
        );
    }
    out.push_str("</url>");
}

/// What a phone or a computer needs to keep the shop as an app.
async fn manifest(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let settings = opened(&st, &h, &org, READS).await?;
    let name = shop_name(&st.records, &org, &settings).await?;
    let mut icons = vec![json!({ "src": "/favicon.svg", "sizes": "any", "type": "image/svg+xml" })];
    if let Some(logo) = logo(&st.records, &org).await? {
        icons.insert(0, json!({ "src": logo, "sizes": "any" }));
    }
    let start = format!("/p/{org}");
    let out = json!({
        "id": start, "start_url": start, "scope": start, "name": name, "short_name": name, "description": settings.page.tagline,
        "display": "standalone", "icons": icons,
    });
    let kind = [(header::CONTENT_TYPE, "application/manifest+json")];
    Ok((kind, out.to_string()).into_response())
}

/// Every address of the shop worth finding.
async fn sitemap(
    State(st): State<AppState>,
    Path(org): Path<String>,
    h: HeaderMap,
) -> ApiResult<Response> {
    let settings = opened(&st, &h, &org, READS).await?;
    let records = &st.records;
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" xmlns:image=\"http://www.google.com/schemas/sitemap-image/1.1\">",
    );
    if !settings.page.test {
        for path in ["", "/shop", "/deals"] {
            entry(&mut out, &page_url(&org, path), "", &[]);
        }
        let lists = [
            (
                "/shop?category=",
                active(records, &org, "categories").await?,
            ),
            ("/shop?collection=", shown_collections(records, &org).await?),
            ("/shop?brand=", active(records, &org, "brands").await?),
            ("/pages/", active(records, &org, "pages").await?),
        ];
        for (path, list) in lists {
            for r in list {
                let at = format!("{path}{}", s(&r.values, "slug"));
                entry(&mut out, &page_url(&org, &at), &r.updated_at, &[]);
            }
        }
        for (slug, _) in super::sellers::shown(records, &org).await? {
            entry(
                &mut out,
                &page_url(&org, &format!("/sellers/{slug}")),
                "",
                &[],
            );
        }
        let on = catalogue::on_sale(&org);
        let mut found = records
            .coll(products::MODULE)
            .find(on)
            .projection(
                doc! { "values.slug": 1, "values.images": 1, "createdAt": 1, "updatedAt": 1 },
            )
            .sort(doc! { "_id": 1 })
            .limit(MOST)
            .await?;
        while let Some(d) = found.try_next().await? {
            let p = product_of(&org, &d);
            entry(&mut out, &p.0, &p.1, &p.2);
        }
    }
    out.push_str("</urlset>");
    let xml = [(header::CONTENT_TYPE, "application/xml; charset=utf-8")];
    Ok((xml, out).into_response())
}

/// The address of a product, when it changed and its photos.
fn product_of(org: &str, d: &Document) -> (String, String, Vec<String>) {
    let r = RecordView::from_doc(d);
    let photos = r.values.get("images").and_then(Value::as_array);
    let photos = photos.into_iter().flatten();
    let images = photos.filter_map(|i| i["id"].as_str());
    (
        page_url(org, &format!("/item/{}", s(&r.values, "slug"))),
        r.updated_at.clone(),
        images.take(10).map(|i| image_url(org, i)).collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dresses_the_page() {
        let shell = "<head><meta name=\"description\" content=\"Old\" /><title>Old</title></head><body></body>";
        assert_eq!(
            dressed(shell, "<title>New</title>"),
            "<head><title>New</title></head><body></body>"
        );
        assert_eq!(dressed("<p>odd</p>", "x"), "<p>odd</p>");
    }

    #[test]
    fn what_people_typed_cannot_leave_its_tag() {
        let head = Head {
            title: "</title><script>alert(1)</script>".into(),
            text: "\"quoted\"".into(),
            data: vec![json!({ "name": "</script><b>" })],
            ..Head::default()
        };
        let out = tags("acme", "Acme & Co", "", &head);
        assert!(!out.contains("<script>alert"), "{out}");
        assert!(out.contains("Acme &amp; Co</title>"), "{out}");
        assert!(out.contains("content=\"&quot;quoted&quot;\""), "{out}");
        assert!(
            out.contains("{\"name\":\"\\u003c/script>\\u003cb>\"}"),
            "{out}"
        );
        assert_eq!(out.matches("</script>").count(), 1);
    }

    #[test]
    fn shortens_at_a_word() {
        let mut v = Values::new();
        v.insert("a".into(), json!(" "));
        v.insert(
            "b".into(),
            json!(format!("One\n two {}", "word ".repeat(60))),
        );
        let text = summary(&v, &["a", "b"]);
        assert!(
            text.starts_with("One two word") && text.ends_with("word..."),
            "{text}"
        );
        assert!(text.chars().count() <= 160);
        assert_eq!(summary(&v, &["a"]), "");
    }
}
