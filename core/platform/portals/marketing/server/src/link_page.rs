//! What a web page says of itself: the title, text and picture chat apps show for a link to it. The page is opened
//! under the rules of the media import (public https only), and only its first part is read.

use crate::media::import;
use crate::util::email_key;
use portal_engine::error::ApiResult;
use serde::Serialize;
use std::collections::HashMap;
use std::net::SocketAddr;
use url::Url;

/// The head of a page is at its start.
const MOST: usize = 512 * 1024;
/// Other addresses a page may lead on to, each checked like the first.
const HOPS: usize = 3;

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Page {
    pub title: String,
    pub description: String,
    pub image: String,
    pub site: String,
}

/// The words of an HTML text, without its codes and double spaces, at most `most` characters.
pub fn plain(s: &str, most: usize) -> String {
    let mut s = s.to_owned();
    for (code, is) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&#x27;", "'"),
        ("&nbsp;", " "),
        ("&amp;", "&"),
    ] {
        s = s.replace(code, is);
    }
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.chars().take(most).collect()
}

/// The attributes of a tag, by their lower-case names.
fn attributes(tag: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut rest = tag;
    while let Some((before, after)) = rest.split_once('=') {
        let name = before.split_whitespace().next_back().unwrap_or_default();
        let after = after.trim_start();
        let (value, left) = match after.chars().next() {
            Some(q @ ('"' | '\'')) => after[1..].split_once(q).unwrap_or((&after[1..], "")),
            _ => after.split_once(char::is_whitespace).unwrap_or((after, "")),
        };
        out.insert(email_key(name), value.to_owned());
        rest = left;
    }
    out
}

/// Reads the card of a page; `at` is where it was found, for pictures with a short address.
pub fn read(html: &str, at: &Url) -> Page {
    let mut said: HashMap<String, String> = HashMap::new();
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find("<meta") {
        let start = from + found + 5;
        let len = lower[start..].find('>').unwrap_or(lower.len() - start);
        let mut a = attributes(&html[start..start + len]);
        let name = a.remove("property").or_else(|| a.remove("name"));
        if let (Some(name), Some(content)) = (name, a.remove("content")) {
            said.entry(email_key(&name)).or_insert(content);
        }
        from = start + len;
    }
    let title = lower.find("<title").and_then(|t| {
        let start = t + lower[t..].find('>')? + 1;
        let len = lower[start..].find("</title")?;
        Some(&html[start..start + len])
    });
    let first = |keys: &[&str], most| {
        keys.iter()
            .filter_map(|k| said.get(*k))
            .map(|v| plain(v, most))
            .find(|v| !v.is_empty())
    };
    let host = at.host_str().unwrap_or_default().trim_start_matches("www.");
    let image = first(&["og:image", "og:image:url", "twitter:image"], 2000)
        .and_then(|i| at.join(&i).ok())
        .filter(|u| u.scheme() == "https");
    Page {
        title: first(&["og:title", "twitter:title"], 200)
            .unwrap_or_else(|| plain(title.unwrap_or_default(), 200)),
        description: first(
            &["og:description", "twitter:description", "description"],
            500,
        )
        .unwrap_or_default(),
        image: image.map(Into::into).unwrap_or_default(),
        site: first(&["og:site_name"], 100).unwrap_or_else(|| host.to_owned()),
    }
}

/// Opens an address somebody typed and reads the page's card.
pub async fn open(raw: &str) -> ApiResult<Page> {
    let (html, at) = fetch(raw).await?;
    Ok(read(&html, &at))
}

/// The HTML of a public page, at most as much of it as a card needs, and where it was in the end.
pub async fn fetch(raw: &str) -> ApiResult<(String, Url)> {
    let mut u = import::parse(raw)?;
    for _ in 0..=HOPS {
        let at = import::addresses(&u).await?;
        match step(&u, &at).await? {
            Step::Html(html) => return Ok((html, u)),
            Step::On(next) => u = import::parse(next.as_str())?,
        }
    }
    Err(import::bad("This address leads on too many times."))
}

/// What one address has: a page, or where it leads to.
#[derive(Debug)]
pub enum Step {
    Html(String),
    On(Url),
}

/// Opens one address at exactly these machines.
pub async fn step(u: &Url, at: &[SocketAddr]) -> ApiResult<Step> {
    let mut res = import::ask(u, at).await?;
    let header = |key: &str| {
        let v = res.headers().get(key).and_then(|v| v.to_str().ok());
        v.unwrap_or_default().to_owned()
    };
    if res.status().is_redirection() {
        let next = u.join(&header("location"));
        return next
            .map(Step::On)
            .map_err(|_| import::bad("This address leads nowhere."));
    }
    import::found(&res, "a page")?;
    if !header("content-type").contains("html") {
        return Err(import::bad("There is no web page at this address."));
    }
    let mut bytes = Vec::new();
    while bytes.len() < MOST
        && let Some(part) = res.chunk().await.map_err(|e| import::unreachable(&e))?
    {
        bytes.extend_from_slice(&part);
    }
    Ok(Step::Html(String::from_utf8_lossy(&bytes).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_of_a_page_is_read_from_its_head() {
        let at = Url::parse("https://www.shop.example/sale/").unwrap();
        let p = read(
            r#"<html><head><TITLE>Plain  title</TITLE><meta name="description" content="Short">
            <meta property='og:title' content='Big &amp; bold &quot;sale&quot;'><meta charset=utf-8>
            <meta content="/pics/a.png" property="og:image"><meta property="og:title" content="Second"></head>"#,
            &at,
        );
        assert_eq!(p.title, "Big & bold \"sale\"");
        assert_eq!(p.description, "Short");
        assert_eq!(p.image, "https://www.shop.example/pics/a.png");
        assert_eq!(p.site, "shop.example");
        let p = read(
            "<title>Only\n a title</title><meta property=og:image content=http://x.example/a.png><meta property=og:site_name content=Shop>",
            &at,
        );
        assert_eq!(
            (p.title.as_str(), p.image.as_str(), p.site.as_str()),
            ("Only a title", "", "Shop")
        );
        assert_eq!(read("<title>Never closed", &at).title, "");
        assert_eq!(read("<meta name=\"x", &at).title, "");
    }
}
