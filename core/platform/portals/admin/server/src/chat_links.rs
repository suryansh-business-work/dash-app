//! The card under a link in team chat: the title, the few words and the name of the site. The server reads the page, so the
//! site never learns who opened the conversation, and only on the open internet: https without a port, a public name, every
//! address of that name public and the connection made to exactly those (`portal_engine::net`), each redirect checked the
//! same way, no proxy, five seconds and 256 KB at most. No picture is loaded. A card is kept a week, "no card" for an hour.

use crate::chat::{self, coll};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use mongodb::IndexModel;
use mongodb::bson::{DateTime, Document, doc};
use mongodb::options::IndexOptions;
use portal_engine::error::ApiResult;
use portal_engine::http::AppState;
use portal_engine::net::public_addresses;
use portal_engine::ratelimit::{Limit, client_ip};
use portal_engine::records::Records;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use url::{Host, Position, Url};

const LINKS: &str = "_chat_links";
const PATIENCE: Duration = Duration::from_secs(5);
const MOST_BYTES: usize = 256 * 1024;
const MOST_HOPS: usize = 4;
const MOST_URL: usize = 2000;
const KEPT_MS: i64 = 7 * 86_400_000;
const EMPTY_KEPT_MS: i64 = 3_600_000;
/// Pages read; cards that are kept cost nothing.
const READS: Limit = Limit::per_minute(60, 300);

pub async fn ensure(records: &Records) -> Result<(), mongodb::error::Error> {
    let ttl = IndexOptions::builder().expire_after(Duration::ZERO).build();
    coll(&records.db, LINKS)
        .create_index(
            IndexModel::builder()
                .keys(doc! { "until": 1 })
                .options(ttl)
                .build(),
        )
        .await
        .map(|_| ())
}

/// The host of an address that may be read at all.
fn host_of(url: &Url) -> Option<String> {
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let Some(Host::Domain(host)) = url.host() else {
        return None;
    };
    let host = host.trim_end_matches('.').to_lowercase();
    let last = host.rsplit('.').next().unwrap_or_default();
    let inside = ["local", "internal", "localhost", "lan", "arpa"].contains(&last);
    (host.contains('.') && !inside).then_some(host)
}

/// Reads pages; with `base`, every request goes to that server instead (the tests).
#[derive(Debug, Clone, Default)]
struct Reader {
    base: Option<String>,
}

impl Reader {
    /// The start of a web page, following redirects; `None` when it cannot or must not be read.
    async fn page(&self, mut url: Url) -> Option<(Url, String)> {
        for _ in 0..MOST_HOPS {
            let answer = self.get(&url).await?;
            if answer.status().is_redirection() {
                url = url
                    .join(answer.headers().get("location")?.to_str().ok()?)
                    .ok()?;
                continue;
            }
            let kind = answer.headers().get("content-type")?.to_str().ok()?;
            if !answer.status().is_success() || !kind.starts_with("text/html") {
                return None;
            }
            return Some((url, start_of(answer).await));
        }
        None
    }

    async fn get(&self, url: &Url) -> Option<reqwest::Response> {
        let host = host_of(url)?;
        let mut client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(PATIENCE)
            .user_agent("DashApp-LinkCard/1");
        let to = if let Some(base) = &self.base {
            format!("{base}{}", &url[Position::BeforePath..])
        } else {
            client = client.resolve_to_addrs(&host, &public_addresses(&host).await.ok()?);
            url.to_string()
        };
        client.build().ok()?.get(to).send().await.ok()
    }
}

/// What a page says of itself stands at its start.
async fn start_of(mut answer: reqwest::Response) -> String {
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = answer.chunk().await {
        bytes.extend_from_slice(&chunk);
        if bytes.len() >= MOST_BYTES {
            bytes.truncate(MOST_BYTES);
            break;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `name="value"` pairs of a tag; names in small letters.
fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = tag;
    while let Some(eq) = rest.find('=') {
        let name = rest[..eq].trim().rsplit(char::is_whitespace).next();
        let name = name.unwrap_or_default().to_ascii_lowercase();
        let after = rest[eq + 1..].trim_start();
        let (value, left) = match after.chars().next() {
            Some(q @ ('"' | '\'')) => after[1..].split_once(q).unwrap_or((&after[1..], "")),
            _ => after.split_once(char::is_whitespace).unwrap_or((after, "")),
        };
        out.push((name, value.to_owned()));
        rest = left;
    }
    out
}

/// Text of a page as people read it: signs written as names, and one space between words.
fn plain(text: &str, most: usize) -> String {
    let mut out = text.to_owned();
    for (name, sign) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#34;", "\""),
        ("&#39;", "'"),
        ("&#x27;", "'"),
        ("&apos;", "'"),
        ("&nbsp;", " "),
        ("&amp;", "&"),
    ] {
        out = out.replace(name, sign);
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    words.join(" ").chars().take(most).collect()
}

/// What the page says of itself, best word first.
fn card_of(url: &Url, page: &str) -> Option<Value> {
    // The same length, so a place found in one is the place in the other.
    let small = page.to_ascii_lowercase();
    let mut said: Vec<(String, String)> = Vec::new();
    let mut at = 0;
    while let Some(from) = small[at..].find("<meta").map(|i| at + i + 5) {
        let to = small[from..].find('>').map_or(small.len(), |i| from + i);
        let all = attributes(&page[from..to]);
        let get = |k: &str| all.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        if let (Some(k), Some(v)) = (get("property").or(get("name")), get("content")) {
            said.push((k.to_ascii_lowercase(), v));
        }
        at = to;
    }
    let first = |keys: &[&str], most: usize| {
        keys.iter()
            .filter_map(|k| said.iter().find(|(n, _)| n == k))
            .map(|(_, v)| plain(v, most))
            .find(|v| !v.is_empty())
    };
    let titled = || {
        let from = small.find("<title")?;
        let from = from + small[from..].find('>')? + 1;
        let to = from + small[from..].find("</title")?;
        Some(plain(&page[from..to], 200)).filter(|v| !v.is_empty())
    };
    let title = first(&["og:title", "twitter:title"], 200).or_else(titled)?;
    let host = url
        .host_str()
        .unwrap_or_default()
        .trim_start_matches("www.");
    Some(json!({
        "title": title,
        "description": first(&["og:description", "description", "twitter:description"], 300).unwrap_or_default(),
        "site": first(&["og:site_name"], 80).unwrap_or_else(|| host.to_owned()), "host": host,
    }))
}

async fn kept(records: &Records, key: &str) -> ApiResult<Option<Document>> {
    let row = doc! { "_id": key, "until": { "$gt": DateTime::now() } };
    Ok(coll(&records.db, LINKS).find_one(row).await?)
}

/// Reads the page and keeps what came of it.
async fn read(records: &Records, reader: &Reader, key: &str, url: Url) -> ApiResult<Value> {
    let page = reader.page(url).await;
    let card = page
        .and_then(|(at, text)| card_of(&at, &text))
        .unwrap_or(Value::Null);
    let ms = if card.is_null() {
        EMPTY_KEPT_MS
    } else {
        KEPT_MS
    };
    let until = DateTime::from_millis(DateTime::now().timestamp_millis() + ms);
    coll(&records.db, LINKS)
        .update_one(
            doc! { "_id": key },
            doc! { "$set": { "card": card.to_string(), "until": until } },
        )
        .upsert(true)
        .await?;
    Ok(card)
}

#[derive(Debug, Deserialize)]
struct Link {
    #[serde(default)]
    url: String,
}

/// `{ card }`; `null` when the page says nothing, cannot be reached or is not on the open internet.
async fn card(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(org): Path<String>,
    Query(q): Query<Link>,
) -> ApiResult<Json<Value>> {
    chat::me(&s, &h, &org).await?;
    let none = || Json(json!({ "card": null }));
    let Ok(mut url) = Url::parse(q.url.trim()) else {
        return Ok(none());
    };
    url.set_fragment(None);
    if url.as_str().len() > MOST_URL || host_of(&url).is_none() {
        return Ok(none());
    }
    let key = format!("{org}|{url}");
    if let Some(row) = kept(&s.records, &key).await? {
        let card = row.get_str("card").unwrap_or("null");
        let card: Value = serde_json::from_str(card).unwrap_or(Value::Null);
        return Ok(Json(json!({ "card": card })));
    }
    s.limiter
        .check("chat-links", client_ip(&h).as_deref(), &org, READS)?;
    let card = read(&s.records, &Reader::default(), &key, url).await?;
    Ok(Json(json!({ "card": card })))
}

pub fn router() -> Router<AppState> {
    Router::new().route("/o/{org}/admin/chat/link-card", get(card))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use axum::http::StatusCode;
    use axum::response::{Html, IntoResponse, Redirect};

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn only_public_https_names_are_read() {
        assert_eq!(
            host_of(&url("https://Example.com./x?y=1")).as_deref(),
            Some("example.com")
        );
        for bad in [
            "http://example.com",
            "https://example.com:8443/",
            "https://me:pw@example.com/",
            "https://127.0.0.1/",
            "https://2130706433/",
            "https://[::1]/",
            "https://localhost/",
            "https://db.internal/",
            "file:///etc/passwd",
        ] {
            assert_eq!(host_of(&url(bad)), None, "{bad}");
        }
    }

    #[test]
    fn a_card_says_what_the_page_says() {
        let page = r#"<HTML><head><title>Plain &amp; simple</title><META content='The  best
            tea' name="Description"><meta charset=utf-8><meta property=og:site_name content="Tea &#39;n more">
            <meta property="og:title" content=""></head>"#;
        assert_eq!(
            card_of(&url("https://www.tea.example/x"), page).unwrap(),
            json!({ "title": "Plain & simple", "description": "The best tea", "site": "Tea 'n more", "host": "tea.example" })
        );
        let page = r#"<title>x</title><meta property="og:title" content="Better"#;
        let c = card_of(&url("https://tea.example/"), page).unwrap();
        assert_eq!(
            (&c["title"], &c["site"]),
            (&json!("Better"), &json!("tea.example"))
        );
        for nothing in ["", "<title>", "<title></title>", "no page at all", "<meta"] {
            assert_eq!(card_of(&url("https://tea.example/"), nothing), None);
        }
    }

    /// A site for the tests; what a hop leads to is checked like the first address.
    async fn site() -> Reader {
        let app = Router::new()
            .route("/tea", get(|| async { Html("<title>Tea</title>") }))
            .route("/moved", get(|| async { Redirect::temporary("/tea") }))
            .route("/loop", get(|| async { Redirect::temporary("/loop") }))
            .route(
                "/inside",
                get(|| async { Redirect::temporary("https://10.0.0.1/tea") }),
            )
            .route("/plain", get(|| async { "<title>No page</title>" }))
            .route(
                "/gone",
                get(|| async {
                    (StatusCode::NOT_FOUND, Html("<title>Gone</title>")).into_response()
                }),
            )
            .route(
                "/huge",
                get(|| async {
                    Html(format!("<title>Huge</title>{}", " ".repeat(2 * MOST_BYTES)))
                }),
            );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        Reader { base: Some(base) }
    }

    #[tokio::test]
    async fn pages_are_read_with_care() {
        let r = site().await;
        let read = async |path: &str| r.page(url(&format!("https://tea.example{path}"))).await;
        assert_eq!(read("/tea").await.unwrap().1, "<title>Tea</title>");
        assert_eq!(read("/moved").await.unwrap().0.path(), "/tea");
        assert_eq!(read("/huge").await.unwrap().1.len(), MOST_BYTES);
        for path in ["/loop", "/inside", "/plain", "/gone"] {
            assert!(read(path).await.is_none(), "{path}");
        }
        // Without the stand-in: a name that leads inside, or nowhere, is never called.
        let real = Reader::default();
        assert!(
            real.page(url("https://nothing-here.invalid/"))
                .await
                .is_none()
        );
    }

    /// What `read` keeps, for the test of the route.
    pub async fn keeps(records: &Records, org: &str, address: &str) -> Value {
        let r = site().await;
        read(records, &r, &format!("{org}|{address}"), url(address))
            .await
            .unwrap()
    }
}
