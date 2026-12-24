//! A lead's website pages: "Scrape pages" discovers up to N pages of the lead's
//! website (its `/sitemap.xml` first, one level of sitemap index, else the homepage's links; only the site's own
//! origin) and saves them as DISCOVERED; "Fetch content" reads one page into readable text (FETCHED, or ERROR with
//! why). The text feeds Ask AI. Pages are listed oldest first and go when the lead is deleted.

use crate::leads::{service, web};
use crate::rules::text;
use crate::store;
use futures::TryStreamExt;
use mongodb::bson::{Bson, DateTime, Document, doc};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::records::Records;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

pub const PAGES: &str = "crm_website_pages";
/// Pages one scrape may discover.
pub const LIMIT_MIN: u32 = 1;
pub const LIMIT_MAX: u32 = 200;
pub const LIMIT_INITIAL: u32 = 20;
/// Readable text kept per page.
pub const MAX_CONTENT_CHARS: usize = 50_000;
pub const TITLE_MAX: usize = 300;
/// The CRM pages' Content-Security-Policy: the engine's default plus the Google Maps embed on the lead page and
/// what an email template shows from elsewhere: its logo and banner are addresses, its fonts come from Google.
pub const CSP: &str = "default-src 'self'; img-src 'self' data: https:; media-src 'self' https:; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' data: https://fonts.gstatic.com; \
connect-src 'self' wss://registrar.vobiz.ai:5063; frame-src https://www.google.com https://maps.google.com; frame-ancestors 'none'; base-uri 'self'; \
form-action 'self'; object-src 'none'";

static LOC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<loc>(.*?)</loc>").expect("regex"));
static HREF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)<a\b[^>]*href=["']([^"']+)["']"#).expect("regex"));
static TITLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").expect("regex"));
static SCRIPT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<script.*?</script>").expect("regex"));
static STYLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<style.*?</style>").expect("regex"));
static NOSCRIPT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<noscript.*?</noscript>").expect("regex"));
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]+>").expect("regex"));
static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("regex"));
static NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&#(\d+);").expect("regex"));
static HEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)&#x([0-9a-f]+);").expect("regex"));

fn coll(records: &Records) -> mongodb::Collection<Document> {
    store::coll(&records.db, PAGES)
}

pub async fn ensure_indexes(db: &mongodb::Database) -> Result<(), mongodb::error::Error> {
    store::coll(db, PAGES)
        .create_index(
            mongodb::IndexModel::builder()
                .keys(doc! { "org": 1, "lead": 1, "url": 1 })
                .options(
                    mongodb::options::IndexOptions::builder()
                        .unique(true)
                        .build(),
                )
                .build(),
        )
        .await?;
    Ok(())
}

/// `&amp;`, `&#39;`, `&#x2014;` … as their characters.
pub fn decode_entities(s: &str) -> String {
    let named = s
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");
    let num = NUM.replace_all(&named, |c: &regex::Captures<'_>| {
        c[1].parse::<u32>()
            .ok()
            .and_then(char::from_u32)
            .map_or_else(|| c[0].to_owned(), String::from)
    });
    let hex = HEX.replace_all(&num, |c: &regex::Captures<'_>| {
        u32::from_str_radix(&c[1], 16)
            .ok()
            .and_then(char::from_u32)
            .map_or_else(|| c[0].to_owned(), String::from)
    });
    hex.replace("&amp;", "&")
}

/// A page's title and its readable text (scripts, styles and tags removed, spaces collapsed, at most 50 000).
pub fn extract_content(html: &str) -> (Option<String>, String) {
    let title = TITLE
        .captures(html)
        .map(|c| {
            decode_entities(c[1].trim())
                .chars()
                .take(TITLE_MAX)
                .collect::<String>()
        })
        .filter(|t| !t.is_empty());
    let body = SCRIPT.replace_all(html, " ");
    let body = STYLE.replace_all(&body, " ");
    let body = NOSCRIPT.replace_all(&body, " ");
    let body = TAG.replace_all(&body, " ");
    let text: String = SPACE
        .replace_all(&decode_entities(&body), " ")
        .trim()
        .chars()
        .take(MAX_CONTENT_CHARS)
        .collect();
    (title, text)
}

/// `<loc>` values of a sitemap.
pub fn sitemap_locs(xml: &str) -> Vec<String> {
    LOC.captures_iter(xml)
        .map(|c| decode_entities(c[1].trim()))
        .filter(|s| !s.is_empty())
        .collect()
}

/// The same-origin links of a page, absolute and without `#…`.
pub fn page_links(html: &str, base: &url::Url) -> Vec<String> {
    let origin = base.origin();
    HREF.captures_iter(html)
        .filter_map(|c| base.join(c[1].trim()).ok())
        .filter(|u| u.origin() == origin)
        .map(|mut u| {
            u.set_fragment(None);
            u.to_string()
        })
        .collect()
}

fn same_origin(link: &str, origin: &url::Origin) -> bool {
    url::Url::parse(link).is_ok_and(|u| &u.origin() == origin)
}

async fn text_of(http: &reqwest::Client, link: &str) -> Option<String> {
    let got = web::fetch(http, link).await.ok()?;
    (got.status < 400).then(|| String::from_utf8_lossy(&got.body).into_owned())
}

/// Up to `limit` pages of a site: its sitemap (one level of index nesting) first, else the homepage and its links.
pub async fn discover(http: &reqwest::Client, site: &url::Url, limit: usize) -> Vec<String> {
    let origin = site.origin();
    let root = site
        .join("/")
        .map_or_else(|_| site.to_string(), |u| u.to_string());
    let root = root.trim_end_matches('/').to_owned();
    let mut found: Vec<String> = Vec::new();
    let push = |u: String, found: &mut Vec<String>| {
        if found.len() < limit && !found.contains(&u) {
            found.push(u);
        }
    };
    if let Some(xml) = text_of(http, &format!("{root}/sitemap.xml")).await {
        for loc in sitemap_locs(&xml) {
            if found.len() >= limit {
                break;
            }
            let lower = loc.to_ascii_lowercase();
            let nested = lower.ends_with(".xml") || lower.contains(".xml?");
            if nested {
                if same_origin(&loc, &origin)
                    && let Some(child) = text_of(http, &loc).await
                {
                    for u in sitemap_locs(&child) {
                        if found.len() >= limit {
                            break;
                        }
                        if same_origin(&u, &origin) {
                            push(u, &mut found);
                        }
                    }
                }
            } else if same_origin(&loc, &origin) {
                push(loc, &mut found);
            }
        }
    }
    if found.is_empty() {
        push(site.to_string(), &mut found);
        if let Some(home) = text_of(http, site.as_str()).await {
            for u in page_links(&home, site) {
                if found.len() >= limit {
                    break;
                }
                push(u, &mut found);
            }
        }
    }
    found.truncate(limit);
    found
}

fn iso(d: &Document, k: &str) -> Value {
    match d.get(k) {
        Some(Bson::DateTime(t)) => json!(t.try_to_rfc3339_string().unwrap_or_default()),
        _ => Value::Null,
    }
}

/// A page as the tab reads it.
pub fn page_view(d: &Document) -> Value {
    let s = |k: &str| d.get_str(k).ok().filter(|x| !x.is_empty());
    json!({
        "id": d.get_str("_id").unwrap_or_default(),
        "lead": d.get_str("lead").unwrap_or_default(),
        "url": d.get_str("url").unwrap_or_default(),
        "title": s("title"),
        "status": d.get_str("status").unwrap_or("DISCOVERED"),
        "httpStatus": d.get_i32("httpStatus").ok(),
        "contentText": s("contentText"),
        "contentChars": d.get_i64("contentChars").unwrap_or(0),
        "error": s("error"),
        "fetchedAt": iso(d, "fetchedAt"),
        "createdAt": iso(d, "createdAt"),
        "updatedAt": iso(d, "updatedAt"),
    })
}

async fn docs(records: &Records, org: &str, lead: &str) -> ApiResult<Vec<Document>> {
    Ok(coll(records)
        .find(doc! { "org": org, "lead": lead })
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .await?
        .try_collect()
        .await?)
}

/// The lead's saved pages (oldest first) and its website.
pub async fn list(records: &Records, org: &str, lead: &str) -> ApiResult<Value> {
    let l = service::lead(records, org, lead).await?;
    let pages: Vec<Value> = docs(records, org, lead)
        .await?
        .iter()
        .map(page_view)
        .collect();
    let unfetched = pages.iter().filter(|p| p["status"] != "FETCHED").count();
    Ok(json!({
        "website": text(&l.values, "website"),
        "pages": pages,
        "unfetched": unfetched,
        "limit": { "min": LIMIT_MIN, "max": LIMIT_MAX, "initial": LIMIT_INITIAL },
    }))
}

/// The lead's fetched pages, for Ask AI (at most `n`).
pub async fn fetched(records: &Records, org: &str, lead: &str, n: i64) -> ApiResult<Vec<Document>> {
    Ok(coll(records)
        .find(doc! { "org": org, "lead": lead, "status": "FETCHED" })
        .sort(doc! { "createdAt": 1, "_id": 1 })
        .limit(n)
        .await?
        .try_collect()
        .await?)
}

/// Discovers up to `limit` pages (clamped to 1..=200) of the lead's website and saves the new ones as DISCOVERED;
/// pages already saved keep their content.
pub async fn scrape(records: &Records, org: &str, lead: &str, limit: i64) -> ApiResult<Value> {
    let l = service::lead(records, org, lead).await?;
    let max = limit.clamp(i64::from(LIMIT_MIN), i64::from(LIMIT_MAX)) as usize;
    let site = text(&l.values, "website")
        .as_deref()
        .and_then(web::normalise_site)
        .ok_or_else(|| {
            ApiError::bad_request("This lead has no website on record. Add one via Edit first.")
        })?;
    if !web::allowed(&site) {
        return Err(ApiError::bad_request(
            "Only public http and https websites can be scraped.",
        ));
    }
    let urls = discover(&web::client(), &site, max).await;
    if urls.is_empty() {
        return Err(ApiError::bad_request(
            "Could not discover any pages for this website.",
        ));
    }
    let mut saved = 0u64;
    for u in &urls {
        let now = DateTime::now();
        let r = coll(records)
            .update_one(
                doc! { "org": org, "lead": lead, "url": u },
                doc! { "$setOnInsert": {
                    "_id": uuid::Uuid::new_v4().simple().to_string(), "status": "DISCOVERED", "contentChars": 0_i64,
                    "createdAt": now, "updatedAt": now,
                } },
            )
            .upsert(true)
            .await?;
        if r.upserted_id.is_some() {
            saved += 1;
        }
    }
    let pages: Vec<Value> = docs(records, org, lead)
        .await?
        .iter()
        .map(page_view)
        .collect();
    Ok(json!({ "discovered": urls.len(), "saved": saved, "pages": pages }))
}

/// Reads one saved page into its title and readable text.
pub async fn fetch_content(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let d = coll(records)
        .find_one(doc! { "_id": id, "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found("Page not found"))?;
    let link = d.get_str("url").unwrap_or_default().to_owned();
    let now = DateTime::now();
    let set = match web::fetch(&web::client(), &link).await {
        Ok(got) if got.status >= 400 => doc! {
            "status": "ERROR", "httpStatus": i32::from(got.status), "error": format!("HTTP {}", got.status),
        },
        Ok(got) => {
            let (title, body) = extract_content(&String::from_utf8_lossy(&got.body));
            doc! {
                "status": "FETCHED", "httpStatus": i32::from(got.status), "error": Bson::Null,
                "title": title.map_or(Bson::Null, Bson::String),
                "contentChars": i64::try_from(body.chars().count()).unwrap_or(0), "contentText": body,
            }
        }
        Err(e) => doc! { "status": "ERROR", "error": e.message },
    };
    let mut set = set;
    set.insert("fetchedAt", now);
    set.insert("updatedAt", now);
    coll(records)
        .update_one(doc! { "_id": id, "org": org }, doc! { "$set": set })
        .await?;
    let saved = coll(records)
        .find_one(doc! { "_id": id, "org": org })
        .await?
        .ok_or_else(|| ApiError::not_found("Page not found"))?;
    Ok(page_view(&saved))
}

pub async fn delete(records: &Records, org: &str, id: &str) -> ApiResult<Value> {
    let r = coll(records)
        .delete_one(doc! { "_id": id, "org": org })
        .await?;
    if r.deleted_count == 0 {
        return Err(ApiError::not_found("Page not found"));
    }
    Ok(json!({ "ok": true }))
}

/// How many pages the lead has saved.
pub async fn count(records: &Records, org: &str, lead: &str) -> ApiResult<u64> {
    Ok(coll(records)
        .count_documents(doc! { "org": org, "lead": lead })
        .await?)
}

/// A deleted lead's pages go with it.
pub async fn forget(records: &Records, org: &str, lead: &str) -> ApiResult<()> {
    coll(records)
        .delete_many(doc! { "org": org, "lead": lead })
        .await?;
    Ok(())
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn content_is_readable_text_and_links_stay_on_the_site() {
        let html = "<html><head><title> Blue &amp; Co </title><style>p{}</style><script>x()</script></head>\
            <body><h1>Menu</h1><p>Tea&nbsp;&#8377;20 &#x2014; fresh</p><noscript>js</noscript>\
            <a href=\"/about#team\">About</a><a href='https://other.in/x'>Out</a><a href=\"contact\">C</a></body></html>";
        let (title, text) = extract_content(html);
        assert_eq!(title.as_deref(), Some("Blue & Co"));
        assert!(text.starts_with("Blue & Co Menu Tea ₹20 — fresh"), "{text}");
        assert!(!text.contains("x()") && !text.contains("js"), "{text}");
        let base = url::Url::parse("https://blue.in/").unwrap();
        assert_eq!(
            page_links(html, &base),
            vec!["https://blue.in/about", "https://blue.in/contact"]
        );
        assert_eq!(
            sitemap_locs(
                "<urlset><url><loc> https://blue.in/a </loc></url><url><loc>https://blue.in/b?x=1&amp;y=2</loc></url></urlset>"
            ),
            vec!["https://blue.in/a", "https://blue.in/b?x=1&y=2"]
        );
        let long = format!("<p>{}</p>", "a ".repeat(40_000));
        assert_eq!(extract_content(&long).1.chars().count(), MAX_CONTENT_CHARS);
    }
}
