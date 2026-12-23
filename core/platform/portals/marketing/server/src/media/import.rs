//! A file for the library from a web address. The server opens what a person typed, so it talks to public machines
//! only: https, no name or port in the address, every address of the host public and the connection to exactly those
//! (a name cannot answer differently the second time), and no redirects.

use super::{MODULE, tidy};
use crate::common::{fields, refuse};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::files;
use portal_engine::mcp::schemars::JsonSchema;
use portal_engine::net::public_addresses;
use portal_engine::records::{Actor, Records};
use reqwest::{Client, Response, redirect};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::net::SocketAddr;
use std::time::Duration;
use url::{Host, Url};

const MAX: usize = 10 * 1024 * 1024;
const TYPES: [&str; 5] = [
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/gif",
    "application/pdf",
];
pub const KINDS: [&str; 5] = ["logo", "background", "photo", "sticker", "document"];

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Wanted {
    /// The file's own address, starting with https://.
    pub url: String,
    /// What to call it; empty takes the file's name.
    pub name: String,
    pub folder: String,
    /// logo, background, photo, sticker or document; a video is always one.
    pub kind: String,
    pub tags: Vec<String>,
    /// What the picture shows.
    pub alt_text: String,
}

/// What was behind the address.
#[derive(Debug)]
pub enum Found {
    File {
        name: String,
        mime: &'static str,
        bytes: Vec<u8>,
    },
    /// Kept by its address: the portal stores no videos.
    Video { name: String },
}

pub fn bad(why: impl Into<String>) -> ApiError {
    let why: String = why.into();
    fields(&[("url", why)])
}

pub fn unreachable(e: &reqwest::Error) -> ApiError {
    bad(if e.is_timeout() {
        "The other site took too long to answer."
    } else {
        "The other site could not be reached."
    })
}

/// The address, if it may be opened at all.
pub fn parse(raw: &str) -> ApiResult<Url> {
    let whole = || bad("Write a whole address, starting with https://");
    let u = Url::parse(raw.trim()).map_err(|_| whole())?;
    if u.scheme() != "https" {
        return Err(whole());
    }
    if !u.username().is_empty() || u.password().is_some() || u.port().is_some() {
        return Err(bad("Use an address without a user name, password or port."));
    }
    Ok(u)
}

fn host(u: &Url) -> String {
    match u.host() {
        Some(Host::Ipv6(ip)) => ip.to_string(),
        Some(h) => h.to_string(),
        None => String::new(),
    }
}

pub async fn addresses(u: &Url) -> ApiResult<Vec<SocketAddr>> {
    let found = public_addresses(&host(u)).await;
    found.map_err(|why| bad(format!("{why} Only public addresses can be opened.")))
}

/// The file's name in an address: its last part, or the site's name.
fn name_in(u: &Url) -> String {
    let last = u.path_segments().and_then(|mut p| p.next_back());
    let last = last.unwrap_or_default().replace("%20", " ");
    if last.trim().is_empty() {
        host(u).replace('.', "-")
    } else {
        files::clean_name(&last)
    }
}

/// Asks for the address at exactly these machines, and follows it nowhere else.
pub async fn ask(u: &Url, at: &[SocketAddr]) -> ApiResult<Response> {
    let http = Client::builder()
        .resolve_to_addrs(&host(u), at)
        .redirect(redirect::Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(60))
        .user_agent("DashApp-Marketing/1.0")
        .build()
        .map_err(|e| ApiError::internal(&e))?;
    let sent = http.get(u.clone()).send().await;
    sent.map_err(|e| unreachable(&e))
}

/// Refuses an answer that is not what was asked for (`what`: "a file").
pub fn found(res: &Response, what: &str) -> ApiResult<()> {
    if res.status().is_success() {
        return Ok(());
    }
    let status = res.status().as_u16();
    Err(bad(format!(
        "The other site answered {status} instead of {what}."
    )))
}

/// Opens the address at exactly these machines, and reads what is there.
pub async fn fetch(u: &Url, at: &[SocketAddr]) -> ApiResult<Found> {
    let mut res = ask(u, at).await?;
    if res.status().is_redirection() {
        return Err(bad(
            "This address leads somewhere else. Use the file's own address.",
        ));
    }
    found(&res, "a file")?;
    let name = name_in(u);
    let says = res.headers().get("content-type");
    let says = says.and_then(|t| t.to_str().ok()).unwrap_or_default();
    if says.starts_with("video/") {
        return Ok(Found::Video { name });
    }
    let bytes = read(&mut res).await?;
    let mime = files::sniff(&bytes, &name).filter(|m| TYPES.contains(m));
    let mime = mime.ok_or_else(|| {
        bad("There is no picture, PDF or video at this address. A web page cannot be imported.")
    })?;
    Ok(Found::File { name, mime, bytes })
}

async fn read(res: &mut Response) -> ApiResult<Vec<u8>> {
    let large = || bad("This file is larger than 10 MB, the most taken here.");
    if res.content_length().is_some_and(|n| n > MAX as u64) {
        return Err(large());
    }
    let mut bytes = Vec::new();
    while let Some(part) = res.chunk().await.map_err(|e| unreachable(&e))? {
        if bytes.len() + part.len() > MAX {
            return Err(large());
        }
        bytes.extend_from_slice(&part);
    }
    Ok(bytes)
}

pub async fn import(records: &Records, org: &str, i: &Wanted, by: &str) -> ApiResult<Value> {
    let u = parse(&i.url)?;
    check(i)?;
    let found = fetch(&u, &addresses(&u).await?).await?;
    keep(records, org, i, &u, found, by).await
}

fn check(i: &Wanted) -> ApiResult<()> {
    let mut problems = Vec::new();
    if let Err(why) = tidy(&i.folder) {
        problems.push(("folder", why));
    }
    if i.name.trim().chars().count() > 80 {
        problems.push(("name", "Keep the name under 80 characters"));
    }
    if !i.kind.is_empty() && i.kind != "video" && !KINDS.contains(&i.kind.as_str()) {
        problems.push(("kind", "Pick what it is for"));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(fields(&problems))
    }
}

/// Saves what was found as a file of the library.
pub async fn keep(
    records: &Records,
    org: &str,
    i: &Wanted,
    u: &Url,
    found: Found,
    by: &str,
) -> ApiResult<Value> {
    let folder = tidy(&i.folder).map_err(refuse)?;
    let mut v = Map::new();
    let (name, kind) = match found {
        Found::Video { name } => {
            v.insert("address".into(), json!(u.as_str()));
            (name, "video")
        }
        Found::File { name, mime, bytes } => {
            let file = files::save(records, org, by, &name, mime, &bytes).await?;
            v.insert("file".into(), file.json());
            let kind = match i.kind.as_str() {
                _ if mime == "application/pdf" => "document",
                k if KINDS.contains(&k) => k,
                _ => "photo",
            };
            (name, kind)
        }
    };
    let called = i.name.trim();
    let name = if called.is_empty() { &name } else { called };
    let name: String = name.chars().take(80).collect();
    v.insert("name".into(), json!(name));
    v.insert("kind".into(), json!(kind));
    v.insert("tags".into(), json!(i.tags));
    v.insert("cameFrom".into(), json!(u.as_str()));
    for (k, x) in [("folder", folder.as_str()), ("altText", i.alt_text.trim())] {
        if !x.is_empty() {
            v.insert(k.into(), json!(x));
        }
    }
    let by = Actor::person(by);
    let made = records.create(org, MODULE, &v, None, &by).await?;
    Ok(json!({ "file": made.json() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_public_addresses_are_opened() {
        let why = |e: ApiError| format!("{:?}", e.extra);
        for (link, says) in [
            ("not a link", "whole address"),
            ("http://example.com/a.png", "https://"),
            ("file:///etc/passwd", "https://"),
            ("https://me:pw@example.com/a.png", "user name"),
            ("https://example.com:8443/a.png", "port"),
        ] {
            let e = why(parse(link).unwrap_err());
            assert!(e.contains(says), "{link}: {e}");
        }
        for (link, says) in [
            ("https://127.0.0.1/a.png", "not a public"),
            ("https://[::1]/a.png", "not a public"),
            ("https://2130706433/a.png", "not a public"),
            ("https://169.254.169.254/latest", "not a public"),
            ("https://localhost/a.png", "not a public"),
            ("https://nothing-here.invalid/a.png", "was not found"),
        ] {
            let e = why(addresses(&parse(link).unwrap()).await.unwrap_err());
            assert!(e.contains(says), "{link}: {e}");
        }
    }

    #[test]
    fn a_name_comes_from_the_address() {
        let n = |l: &str| name_in(&Url::parse(l).unwrap());
        assert_eq!(n("https://a.com/x/My%20photo.png?s=1"), "My photo.png");
        assert_eq!(n("https://files.a.com/"), "files-a-com");
    }
}
