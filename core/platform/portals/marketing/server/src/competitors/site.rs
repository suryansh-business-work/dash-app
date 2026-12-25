//! What the first page of a website does for visitors and search engines: twelve checks, the same for a competitor and
//! for ourselves. A manager asks for it; then the first page and the site map are opened once, like any visitor does,
//! under the rules of the media import (public https only). Its words are kept for the AI analysis.

use super::Competitor;
use crate::common::refuse;
use crate::link_page;
use crate::media::import;
use crate::store::{self, Kept, Row};
use mongodb::bson::doc;
use portal_engine::error::ApiResult;
use portal_engine::records::Records;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

pub const SITES: &str = "_competitor_sites";
/// Characters of the page AI reads.
const WORDS: usize = 4000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Site {
    pub competitor: String,
    /// The address it was in the end.
    pub url: String,
    /// The keys of the checks that passed; the others did not.
    pub passed: Vec<String>,
    pub words: String,
}

impl Kept for Site {
    const COLL: &'static str = SITES;
    const GONE: &'static str = "This website was not checked.";
}

/// Each check: what it looks at, and what is wrong without it.
const CHECKS: [(&str, &str, &str); 12] = [
    (
        "title",
        "Title",
        "Give the page a title of 10 to 70 characters; it is the headline in search results.",
    ),
    (
        "description",
        "Description",
        "Describe the page in 50 to 170 characters; it is the text under the headline in search results.",
    ),
    (
        "card",
        "Share card",
        "Add a title and a picture for people who share the link in chats and networks.",
    ),
    (
        "phone",
        "Phone view",
        "Tell browsers the page fits a phone (the viewport tag).",
    ),
    (
        "sitemap",
        "Site map",
        "Put a sitemap.xml on the website, so search engines find every page.",
    ),
    (
        "data",
        "Structured data",
        "Describe the business for search engines (JSON-LD): name, address, hours.",
    ),
    (
        "heading",
        "One main heading",
        "Say what the page is about in exactly one main heading.",
    ),
    (
        "language",
        "Language",
        "Say which language the page is in, for search and screen readers.",
    ),
    (
        "step",
        "Next step",
        "Offer something to do: call, write, book, order or a form.",
    ),
    ("prices", "Prices", "Show a price, or from what price."),
    (
        "news",
        "News or blog",
        "Link to news, a blog or a magazine; fresh pages bring visitors.",
    ),
    (
        "pictures",
        "Words for pictures",
        "Describe the pictures (alt texts), for search and for people who cannot see them.",
    ),
];

/// What a page shows: without scripts, styles and tags.
fn words(html: &str) -> String {
    let mut out = String::new();
    // As long as the page itself, so a place in one is the same place in the other.
    let low = html.to_ascii_lowercase();
    let mut rest = html;
    while let Some((text, after)) = rest.split_once('<') {
        out.push_str(text);
        out.push(' ');
        let name: String = after
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        let close = format!("</{}", name.to_lowercase());
        let hidden = ["script", "style", "noscript", "svg", "head"];
        let after = if hidden.contains(&name.to_lowercase().as_str()) {
            let end = low[low.len() - after.len()..].find(&close);
            end.map_or("", |n| &after[n..])
        } else {
            after
        };
        rest = after.split_once('>').map_or("", |(_, r)| r);
    }
    out.push_str(rest);
    link_page::plain(&out, usize::MAX)
}

fn has_price(words: &str) -> bool {
    let signs = ["₹", "$", "€", "£", "Rs", "INR", "USD", "EUR"];
    let digit = |s: Option<char>| s.is_some_and(|c| c.is_ascii_digit());
    signs.iter().any(|sign| {
        words.match_indices(sign).any(|(at, _)| {
            digit(
                words[at + sign.len()..]
                    .trim_start_matches(['.', ' '])
                    .chars()
                    .next(),
            ) || digit(words[..at].trim_end().chars().next_back())
        })
    })
}

/// The keys of the checks a page passes.
fn passed(html: &str, at: &Url, sitemap: bool) -> Vec<String> {
    let low = html.to_ascii_lowercase();
    let card = link_page::read(html, at);
    let long = |s: &str, from: usize, to: usize| (from..=to).contains(&s.chars().count());
    let any = |all: &[&str]| all.iter().any(|x| low.contains(x));
    let links: Vec<&str> = low
        .split("href=")
        .skip(1)
        .map(|l| {
            l.trim_start_matches(['"', '\''])
                .split(['"', '\'', ' ', '>'])
                .next()
                .unwrap_or_default()
        })
        .collect();
    let leads = |all: &[&str]| links.iter().any(|l| all.iter().any(|x| l.contains(x)));
    let pictures: Vec<&str> = low
        .split("<img")
        .skip(1)
        .map(|t| t.split('>').next().unwrap_or_default())
        .collect();
    let described = pictures.iter().filter(|p| p.contains("alt=")).count();
    let is = |key: &str| match key {
        "title" => long(&card.title, 10, 70),
        "description" => long(&card.description, 50, 170),
        "card" => low.contains("og:title") && !card.image.is_empty(),
        "phone" => any(&["name=\"viewport\"", "name='viewport'", "name=viewport"]),
        "sitemap" => sitemap,
        "data" => any(&["application/ld+json", "itemtype="]),
        "heading" => low.matches("<h1").count() == 1,
        "language" => low
            .split_once("<html")
            .is_some_and(|(_, r)| r.split('>').next().is_some_and(|t| t.contains("lang="))),
        "step" => {
            low.contains("<form")
                || leads(&[
                    "tel:", "mailto:", "wa.me", "contact", "book", "order", "cart", "shop",
                ])
        }
        "prices" => has_price(&words(html)),
        "news" => leads(&["blog", "news", "magazin", "article", "stories"]),
        _ => described * 10 >= pictures.len() * 8,
    };
    CHECKS
        .iter()
        .filter(|(key, _, _)| is(key))
        .map(|(key, _, _)| (*key).to_owned())
        .collect()
}

/// Whether the website has a site map where everybody looks for it.
async fn sitemap(at: &Url) -> ApiResult<bool> {
    let url = import::parse(
        at.join("/sitemap.xml")
            .unwrap_or_else(|_| at.clone())
            .as_str(),
    )?;
    let there = import::addresses(&url).await?;
    Ok(import::ask(&url, &there).await?.status().is_success())
}

/// Opens the website of one on the list and keeps what the checks say.
pub async fn check(records: &Records, org: &str, id: &str, by: &str) -> ApiResult<()> {
    let c = store::get::<Competitor>(records, org, id).await?.data;
    let Some(host) = c.host() else {
        return Err(refuse("Add its website first."));
    };
    let whole = if c.website.starts_with("https://") {
        c.website
    } else {
        format!("https://{host}")
    };
    let (html, at) = link_page::fetch(&whole).await?;
    let map = sitemap(&at).await.unwrap_or(false);
    keep(records, org, id, (&html, &at, map), by).await
}

async fn keep(
    records: &Records,
    org: &str,
    id: &str,
    (html, at, map): (&str, &Url, bool),
    by: &str,
) -> ApiResult<()> {
    store::remove(records, org, SITES, doc! { "data.competitor": id }).await?;
    let site = Site {
        competitor: id.into(),
        url: at.to_string(),
        passed: passed(html, at, map),
        words: words(html).chars().take(WORDS).collect(),
    };
    store::add(records, org, site, by).await?;
    Ok(())
}

pub async fn of(records: &Records, org: &str, id: &str) -> ApiResult<Option<Row<Site>>> {
    let all = store::find(records, org, doc! { "data.competitor": id }).await?;
    Ok(all.into_iter().next())
}

/// The checks of one next to ours; null before the first one.
pub async fn view(records: &Records, org: &str, id: &str, own: Option<&str>) -> ApiResult<Value> {
    let Some(site) = of(records, org, id).await? else {
        return Ok(Value::Null);
    };
    let ours = match own.filter(|o| *o != id) {
        Some(own) => of(records, org, own).await?,
        None => None,
    };
    let has = |s: &Row<Site>, key: &str| s.data.passed.iter().any(|p| p == key);
    let checks: Vec<Value> = CHECKS
        .iter()
        .map(|(key, label, advice)| {
            json!({ "key": key, "label": label, "ok": has(&site, key), "own": ours.as_ref().map(|o| has(o, key)), "advice": advice })
        })
        .collect();
    Ok(json!({
        "url": site.data.url, "at": site.json()["createdAt"], "score": score(&site.data), "own": ours.map(|o| score(&o.data)), "checks": checks,
    }))
}

fn score(s: &Site) -> usize {
    (s.passed.len() * 100 + CHECKS.len() / 2) / CHECKS.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{ORG, World, world_of};
    use axum::http::{Method, StatusCode as S};
    use mongodb::bson::Document;

    const GOOD: &str = r#"<!doctype html><html lang="en"><head><title>Blue Cafe, coffee and cake in Pune</title>
        <meta name="description" content="Fresh coffee, home made cake and quiet tables in the middle of Pune, open every day from eight.">
        <meta property="og:title" content="Blue Cafe, coffee and cake"><meta property="og:image" content="https://blue.example/a.png">
        <meta name="viewport" content="width=device-width"><script type="application/ld+json">{"price": "$5"}</script></head>
        <body><h1>Coffee &amp; cake</h1><img src="a.png" alt="A cup"><p>Flat white Rs. 180</p><a href="/blog">Blog</a><a href='tel:+9120'>Call</a></body></html>"#;

    #[test]
    fn a_page_is_checked_for_what_visitors_and_search_need() {
        let at = Url::parse("https://blue.example/").unwrap();
        assert_eq!(passed(GOOD, &at, true).len(), 12);
        assert_eq!(words(GOOD), "Coffee & cake Flat white Rs. 180 Blog Call");
        let poor =
            "<html><title>Hi</title><h1>a</h1><h1>b</h1><img src=x><script>var a = '$5'</script>";
        assert_eq!(passed(poor, &at, false), Vec::<String>::new());
        assert!(has_price("from 12 € a month") && !has_price("We take $ and €"));
        assert_eq!(words("a <script>never closed"), "a");
    }

    async fn see(w: &World, id: &str) -> Value {
        let path = format!("/competitors/{id}");
        w.ok(&w.member, Method::GET, &path, None).await["site"].clone()
    }

    #[tokio::test]
    async fn a_website_is_compared_with_ours_and_read_by_ai() {
        let w = world_of(true).await;
        let new = |v: Value| {
            let w = &w;
            async move {
                let v = w.ok(&w.owner, Method::POST, "/competitors", Some(v)).await;
                v["id"].as_str().unwrap().to_owned()
            }
        };
        let own = new(json!({ "name": "Us", "own": true })).await;
        let id = new(json!({ "name": "Blue", "website": "https://blue.example.com" })).await;
        // Never asked in a test: it becomes an address inside the machine, which is refused.
        w.h.records
            .db
            .collection::<Document>(Competitor::COLL)
            .update_one(
                doc! { "_id": &id },
                doc! { "$set": { "data.website": "https://localhost" } },
            )
            .await
            .unwrap();
        let path = |id: &str| format!("/competitors/{id}/website");
        for id in [&own, &id] {
            // No website, and one that is not public.
            w.refused(
                &w.owner,
                Method::POST,
                &path(id),
                None,
                S::UNPROCESSABLE_ENTITY,
            )
            .await;
        }
        w.refused(&w.member, Method::POST, &path(&id), None, S::FORBIDDEN)
            .await;
        assert_eq!(see(&w, &id).await, Value::Null);
        let at = Url::parse("https://blue.example/").unwrap();
        for _ in 0..2 {
            keep(&w.h.records, ORG, &id, (GOOD, &at, false), "o")
                .await
                .unwrap();
        }
        let v = see(&w, &id).await;
        assert_eq!((&v["score"], &v["own"]), (&json!(92), &Value::Null));
        assert_eq!(v["checks"][4]["ok"], false);
        keep(&w.h.records, ORG, &own, ("<html>", &at, true), "o")
            .await
            .unwrap();
        let v = see(&w, &id).await;
        assert_eq!(
            (&v["own"], &v["checks"][4]["own"]),
            (&json!(17), &json!(true))
        );
        assert_eq!(see(&w, &own).await["own"], Value::Null);
        w.foreign(Method::POST, &path(&id), json!({})).await;
        w.ok(
            &w.owner,
            Method::POST,
            &format!("/competitors/{id}/remove"),
            None,
        )
        .await;
        assert!(of(&w.h.records, ORG, &id).await.unwrap().is_none());
        w.h.drop().await;
    }
}
