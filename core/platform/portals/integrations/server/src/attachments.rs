//! Files that go out with an email. A request names them by their address in one of this platform's portals (a public
//! file link); nothing else is fetched, so a request cannot make this server read internal addresses.

use crate::http::Ctx;
use futures::StreamExt;
use portal_engine::catalog::catalog;
use portal_engine::config::portal_url;
use portal_engine::net::public_ip;
use std::net::SocketAddr;
use std::time::Duration;

pub const MAX_FILES: usize = 10;
/// Of all files together. Providers take 10 to 40 MB of encoded email; this stays below the smallest.
pub const MAX_BYTES: usize = 7 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for File {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} ({}, {} bytes)",
            self.name,
            self.mime,
            self.bytes.len()
        )
    }
}

/// The address, when it is a file of one of this platform's portals.
fn ours(link: &str) -> Result<url::Url, String> {
    let wrong = || format!("\"{link}\" is not a file of this platform, so it cannot be attached.");
    let u = url::Url::parse(link.trim()).map_err(|_| wrong())?;
    let known = catalog()
        .apps
        .iter()
        .any(|a| url::Url::parse(&portal_url(&a.id)).is_ok_and(|p| p.origin() == u.origin()));
    // The portals themselves are on https, so a file of theirs is too.
    let plain = u.username().is_empty() && u.password().is_none();
    if known && plain && u.path().starts_with("/api/") {
        Ok(u)
    } else {
        Err(wrong())
    }
}

/// A file name as the sender named it, without anything that could leave the header.
fn file_name(disposition: &str, u: &url::Url) -> String {
    let named = disposition
        .split(';')
        .filter_map(|p| p.trim().split_once('='))
        .find_map(|(k, v)| match k.to_lowercase().as_str() {
            "filename*" => v.rsplit("''").next().map(|v| {
                percent_encoding::percent_decode_str(v)
                    .decode_utf8_lossy()
                    .into_owned()
            }),
            "filename" => Some(v.trim_matches('"').to_owned()),
            _ => None,
        })
        .unwrap_or_default();
    let name = if named.trim().is_empty() {
        u.path_segments()
            .and_then(Iterator::last)
            .unwrap_or_default()
            .to_owned()
    } else {
        named
    };
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '"' | '\\' | '/' | '<' | '>' | ':'))
        .take(120)
        .collect();
    if name.trim().is_empty() {
        "file".into()
    } else {
        name.trim().to_owned()
    }
}

async fn get(ctx: &Ctx, u: &url::Url) -> Result<reqwest::Response, String> {
    let failed =
        |e: reqwest::Error| format!("An attachment could not be read: {}", e.without_url());
    // Tests answer from the mock server.
    if ctx.base.is_some() {
        return ctx
            .http
            .get(ctx.url(u.as_str()))
            .send()
            .await
            .map_err(|e| format!("An attachment could not be read: {e}"));
    }
    let host = u.host_str().unwrap_or_default().to_owned();
    let at: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 443))
        .await
        .map_err(|_| format!("There is no site called {host}."))?
        .collect();
    if at.is_empty() || !at.iter().all(|a| public_ip(a.ip())) {
        return Err(format!("{host} is not on the open internet."));
    }
    // Asked exactly where it was checked, and never sent on to another address.
    reqwest::Client::builder()
        .resolve_to_addrs(&host, &at)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .https_only(true)
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(failed)?
        .get(u.clone())
        .send()
        .await
        .map_err(failed)
}

/// Reads the files of `links`, at most [`MAX_FILES`] and [`MAX_BYTES`] together.
pub async fn read(ctx: &Ctx, links: &[String]) -> Result<Vec<File>, String> {
    if links.len() > MAX_FILES {
        return Err(format!("An email takes at most {MAX_FILES} attachments."));
    }
    let mut left = MAX_BYTES;
    let mut files = Vec::new();
    for link in links {
        let u = ours(link)?;
        files.push(take(ctx, &u, &mut left, MAX_BYTES).await?);
    }
    Ok(files)
}

/// One file from an https address on the open internet (a recording to write down), at most `max` bytes.
pub async fn fetch(ctx: &Ctx, link: &str, max: usize) -> Result<File, String> {
    let u = url::Url::parse(link.trim())
        .ok()
        .filter(|u| {
            u.scheme() == "https"
                && u.username().is_empty()
                && u.password().is_none()
                && u.port().is_none()
        })
        .ok_or("Give the https address of the file.")?;
    let mut left = max;
    take(ctx, &u, &mut left, max).await
}

/// Reads one file, taking its size off `left`.
async fn take(ctx: &Ctx, u: &url::Url, left: &mut usize, most: usize) -> Result<File, String> {
    let too_big = || {
        format!(
            "The files are larger than {} MB together.",
            most / 1024 / 1024
        )
    };
    let res = get(ctx, u).await?;
    if !res.status().is_success() {
        return Err(format!(
            "The file {} answered {}.",
            u.path(),
            res.status().as_u16()
        ));
    }
    let header = |k: &str| {
        res.headers()
            .get(k)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    let name = file_name(&header("content-disposition"), u);
    let mime = header("content-type");
    let mime = mime.split(';').next().unwrap_or_default().trim().to_owned();
    let mut bytes = Vec::new();
    let mut body = res.bytes_stream();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|_| "A file broke off while it was read.".to_owned())?;
        *left = left.checked_sub(chunk.len()).ok_or_else(too_big)?;
        bytes.extend_from_slice(&chunk);
    }
    Ok(File {
        name,
        mime: if mime.contains('/') {
            mime
        } else {
            "application/octet-stream".into()
        },
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_files_of_the_platform() {
        let good = format!("{}/api/f/abc", portal_url("uploads"));
        assert!(ours(&good).is_ok(), "{good}");
        for bad in [
            "http://uploads.dashapp.cloud/api/f/abc",
            "https://user:x@uploads.dashapp.cloud/api/f/abc",
            "https://uploads.dashapp.cloud:8443/api/f/abc",
            "https://uploads.dashapp.cloud.evil.example/api/f/abc",
            "https://uploads.dashapp.cloud/other",
            "https://169.254.169.254/api/latest",
            "file:///etc/passwd",
            "nonsense",
        ] {
            assert!(ours(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn knows_the_open_internet() {
        for ip in ["8.8.8.8", "2606:4700::1111"] {
            assert!(public_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "172.18.0.2",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
            "2001:db8::1",
        ] {
            assert!(!public_ip(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn names_files() {
        let u = url::Url::parse("https://x.example/api/f/k1.pdf").unwrap();
        assert_eq!(file_name("", &u), "k1.pdf");
        assert_eq!(
            file_name(
                "attachment; filename=\"a.pdf\"; filename*=UTF-8''b%20c.pdf",
                &u
            ),
            "a.pdf"
        );
        assert_eq!(
            file_name("inline; filename*=UTF-8''b%20c.pdf", &u),
            "b c.pdf"
        );
        assert_eq!(file_name("inline; filename=\"../../x\r\"", &u), "....x");
        assert_eq!(
            file_name("", &url::Url::parse("https://x.example/").unwrap()),
            "file"
        );
    }
}
