//! The renderer's calls to the portals, over the private network and signed as an internal call
//! (`portal_engine::internal`): read an export job from Marketing, fetch media, and keep the video in Uploads through
//! its upload in parts, as the person who asked for it.

use crate::places::Places;
use portal_engine::internal::{ACTOR, SERVICE};
use reqwest::{Client, Method, RequestBuilder, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub const NAME: &str = "reel-render";
/// The portal that keeps the reels, and the one that keeps files.
pub const REELS: &str = "marketing";
pub const FILES: &str = "uploads";

/// An export job, as Marketing gives it to its renderer.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub title: String,
    pub format: String,
    pub resolution: String,
    pub aspect: String,
    /// `queued`, `rendering`, `done`, `failed` or `cancelled`.
    pub status: String,
    pub subtitles: bool,
    pub version_number: i64,
    /// The timeline as JSON.
    pub timeline: String,
}

pub struct Platform {
    client: Client,
    pub places: Places,
    token: String,
    /// The most bytes one media file may have.
    pub max_bytes: u64,
}

fn failed(what: &str, e: impl std::fmt::Display) -> String {
    format!("{what}: {e}")
}

/// What a portal said when it did not do what was asked.
async fn refused(what: &str, res: Response) -> String {
    let status = res.status().as_u16();
    let body: Value = res
        .bytes()
        .await
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    match body["error"].as_str() {
        Some(e) => format!("{what} ({status}): {e}"),
        None => format!("{what} ({status})"),
    }
}

async fn json_of(what: &str, res: Response) -> Result<Value, String> {
    if !res.status().is_success() {
        return Err(refused(what, res).await);
    }
    let bytes = res.bytes().await.map_err(|e| failed(what, e))?;
    serde_json::from_slice(&bytes).map_err(|e| failed(what, e))
}

impl Platform {
    pub fn new(places: Places, token: &str) -> Self {
        Self {
            client: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(std::time::Duration::from_secs(10))
                .build()
                .unwrap_or_default(),
            places,
            token: token.to_owned(),
            max_bytes: 500 * 1024 * 1024,
        }
    }

    fn ask(&self, method: Method, url: &str, actor: &str) -> RequestBuilder {
        self.client
            .request(method, url)
            .bearer_auth(&self.token)
            .header(SERVICE, NAME)
            .header(ACTOR, actor)
            .header("x-portal-request", "1")
    }

    /// The job, with the timeline it was asked with.
    pub async fn job(&self, org: &str, id: &str, actor: &str) -> Result<Job, String> {
        let url = format!(
            "{}/api/internal/reel-exports/{org}/{id}",
            self.places.private(REELS)
        );
        let what = "Reading the export job";
        let res = self
            .ask(Method::GET, &url, actor)
            .send()
            .await
            .map_err(|e| failed(what, e))?;
        serde_json::from_value(json_of(what, res).await?).map_err(|e| failed(what, e))
    }

    /// Saves a clip's media at `to`, no larger than [`Platform::max_bytes`].
    pub async fn fetch(&self, address: &str, to: &Path, actor: &str) -> Result<(), String> {
        let url = self.places.fetch(address, REELS)?;
        let what = format!("Fetching {address}");
        let mut res = self
            .ask(Method::GET, &url, actor)
            .send()
            .await
            .map_err(|e| failed(&what, e))?;
        if !res.status().is_success() {
            return Err(refused(&what, res).await);
        }
        let mut file = tokio::fs::File::create(to)
            .await
            .map_err(|e| failed(&what, e))?;
        let mut got = 0u64;
        while let Some(chunk) = res.chunk().await.map_err(|e| failed(&what, e))? {
            got += chunk.len() as u64;
            if got > self.max_bytes {
                return Err(format!(
                    "{address} is larger than {} MB.",
                    self.max_bytes / 1024 / 1024
                ));
            }
            file.write_all(&chunk).await.map_err(|e| failed(&what, e))?;
        }
        file.flush().await.map_err(|e| failed(&what, e))
    }

    /// Keeps the file at `path` in the Uploads library as `name`, seen by the team, and gives the address people open
    /// it at.
    pub async fn keep(
        &self,
        org: &str,
        actor: &str,
        name: &str,
        path: &Path,
    ) -> Result<String, String> {
        let what = "Keeping the video in Uploads";
        let size = tokio::fs::metadata(path)
            .await
            .map_err(|e| failed(what, e))?
            .len();
        let base = format!("{}/api/o/{org}/library/uploads", self.places.private(FILES));
        let body = json!({ "name": name, "size": size, "visibility": "team" });
        let res = self
            .ask(Method::POST, &base, actor)
            .header("content-type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| failed(what, e))?;
        let started = json_of(what, res).await?;
        let id = started["id"].as_str().unwrap_or_default().to_owned();
        let part = started["partSize"].as_u64().unwrap_or(0);
        let parts = started["parts"].as_u64().unwrap_or(0);
        if id.is_empty() || part == 0 {
            return Err(format!("{what}: Uploads did not start the upload."));
        }
        let mut file = tokio::fs::File::open(path)
            .await
            .map_err(|e| failed(what, e))?;
        for n in 0..parts {
            let want = usize::try_from(part.min(size - n * part)).unwrap_or(0);
            let mut bytes = vec![0; want];
            file.read_exact(&mut bytes)
                .await
                .map_err(|e| failed(what, e))?;
            let res = self
                .ask(Method::PUT, &format!("{base}/{id}/parts/{n}"), actor)
                .header("content-type", "application/octet-stream")
                .body(bytes)
                .send()
                .await
                .map_err(|e| failed(what, e))?;
            if !res.status().is_success() {
                return Err(refused(what, res).await);
            }
        }
        let res = self
            .ask(Method::POST, &format!("{base}/{id}/finish"), actor)
            .send()
            .await
            .map_err(|e| failed(what, e))?;
        let file = json_of(what, res).await?;
        let fid = file["id"].as_str().unwrap_or_default();
        Ok(format!(
            "{}/api/o/{org}/library/files/{fid}/content",
            self.places.public(FILES)
        ))
    }
}
